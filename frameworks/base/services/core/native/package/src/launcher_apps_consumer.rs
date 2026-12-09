// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherApps' original PackageManagerInternal/Computer reads. Each entry selects its own
//! Computer at the original call, and generated ActivityInfo/ApplicationInfo share that state.
//! These are Package-owned reads, not a second package database or a LauncherApps cache.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{PackageSnapshot, PackageSnapshotAuthority, UnpublishedNativePackageOwner};
use super::package_binder::{MetadataSources, NativePackageManagerService,
    PackageMetadataQuerySources};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::IntentQuery;
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
    component_matches_user_state, package_is_available, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE};
use crate::native_package_state::manifest::{ComponentKind, ManifestComponent, PackageManifest};
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    NativeActivityInfo::NativeActivityInfo, NativeApplicationInfo::NativeApplicationInfo,
    NativeComponent::NativeComponent};

type Result<T> = std::result::Result<T, CallbackFailure>;
const DIRECT_BOOT: u32 = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;

fn native(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}
fn original(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}
fn sources(metadata: &MetadataSources) -> Result<PackageMetadataQuerySources> {
    metadata.lock().map_err(|_| native("Package metadata lock poisoned"))?.clone()
        .ok_or_else(|| native("Package metadata sources missing before publication"))
}

/// The same fields of PackageSetting's IncrementalStatesInfo, read at its separate PMI call.
pub struct LauncherIncrementalStates {
    /// Original PackageSetting.isLoading(), including NaN comparison behavior.
    pub loading: bool,
    /// Original persisted/loading-callback progress.
    pub progress: f32,
    /// Original persisted completion time; it is not sampled by this reader.
    pub completed_time: i64,
}

/// Pure read adapter over the original PMS authority and its already-published User sources.
#[derive(Clone)]
pub struct NativeLauncherAppsPackageAdapter {
    authority: PackageSnapshotAuthority,
    metadata: MetadataSources,
}

/// The original repeated getActivityInfo(GET_META_DATA) result and its same-query Bundle.
pub struct ShortcutActivityMetadata {
    /// ActivityInfo from this same GET_META_DATA Computer query.
    pub activity: NativeActivityInfo,
    /// That same parsed activity's metadata values, in their original order.
    pub metadata: Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeServiceMetaData::NativeServiceMetaData>,
}

fn shortcut_activity_original(activity: NativeActivityInfo,
    metadata: Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeServiceMetaData::NativeServiceMetaData>) -> Result<
    native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeShortcutActivity::NativeShortcutActivity> {
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeShortcutActivity::NativeShortcutActivity;
    Ok(NativeShortcutActivity {
        packageName: String::from_utf16(&activity.component.packageName)
            .map_err(|_| native("PMS generated Shortcut activity package is not scalar"))?,
        className: String::from_utf16(&activity.component.className)
            .map_err(|_| native("PMS generated Shortcut activity class is not scalar"))?,
        enabled: activity.enabled, exported: activity.exported,
        applicationEnabled: activity.applicationInfo.enabled,
        applicationFlags: activity.applicationInfo.flags,
        applicationResources: activity.applicationInfo.applicationResources,
        metadata,
    })
}

impl UnpublishedNativePackageOwner {
    /// Retains the existing composition slot. No flag query, wait, Binder facade or cache is made.
    pub fn launcher_apps_package_adapter(&self) -> std::result::Result<NativeLauncherAppsPackageAdapter, String> {
        let metadata = self.lock_composition()?.package_metadata_sources.clone();
        Ok(NativeLauncherAppsPackageAdapter { authority: self.snapshot_authority(), metadata })
    }
}

impl NativeLauncherAppsPackageAdapter {
    pub(crate) fn from_captured(authority: PackageSnapshotAuthority, metadata: MetadataSources) -> Self {
        Self { authority, metadata }
    }
    fn computer(&self) -> Result<std::sync::Arc<super::computer::Computer>> {
        self.authority.computer_snapshots.unfiltered(&self.authority).map_err(native)
    }

    /// ApplicationPackageManager's MAIN/INFO query followed by MAIN/LAUNCHER.
    pub(crate) fn launch_intent_for_package(&self, package: &str, user: i32)
        -> Result<Option<native_framework::native_intent::Intent>> {
        use native_framework::native_intent::{ComponentName, Intent};
        const MAIN: &str = "android.intent.action.MAIN";
        const CATEGORY_INFO: &str = "android.intent.category.INFO";
        const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";
        const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
        let package16: Vec<u16> = package.encode_utf16().collect();
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        for category in [CATEGORY_INFO, CATEGORY_LAUNCHER] {
            let activities = self.query_activities(caller, MAIN, Some(category),
                Some(&package16), None, 0, user)?;
            if let Some(result) = activities.first() {
                let class = String::from_utf16(&result.component.className).map_err(CallbackFailure::new)?;
                let result_package = String::from_utf16(&result.component.packageName)
                    .map_err(CallbackFailure::new)?;
                let mut intent = Intent::with_action(MAIN);
                intent.add_category(category);
                intent.package_name = Some(package.to_owned());
                intent.component = Some(ComponentName::new(result_package, class));
                intent.flags = FLAG_ACTIVITY_NEW_TASK;
                return Ok(Some(intent));
            }
        }
        Ok(None)
    }

    /// IPackageManager's original selected Shortcut ResolveInfo query. Entry is
    /// the retained Context PM Binder, not the LauncherApps LocalService adapter.
    pub fn shortcut_query_original(&self, package: &str, class: Option<&str>, main: bool,
        flags: i64, user: i32) -> Result<Vec<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeShortcutActivity::NativeShortcutActivity>> {
        if flags != 0x000c_2200 {
            return Err(native("Shortcut queryIntentActivities selected flags are not paired"));
        }
        let component = class.map(|class| NativeComponent { packageName: package.to_utf16_vec(),
            className: class.to_utf16_vec() });
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        self.query_activities(caller, if main { "android.intent.action.MAIN" } else { "" },
            main.then_some("android.intent.category.LAUNCHER"),
            Some(&package.to_utf16_vec()), component.as_ref(), flags as u32, user)?
            .into_iter().map(|activity| shortcut_activity_original(activity, Vec::new())).collect()
    }

    /// The separate original getActivityInfo(GET_META_DATA) call captures its
    /// own Computer and retains the same generated ApplicationInfo resources.
    pub fn shortcut_metadata_original(&self, package: &str, class: &str, user: i32)
        -> Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeShortcutActivity::NativeShortcutActivity>> {
        let component = NativeComponent { packageName: package.to_utf16_vec(),
            className: class.to_utf16_vec() };
        self.shortcut_activity_metadata(&component, user)?.map(|value|
            shortcut_activity_original(value.activity, value.metadata)).transpose()
    }

    /// Performs the original separate activity metadata read on its own Computer.
    pub fn shortcut_activity_metadata(&self, component: &NativeComponent, user: i32)
        -> Result<Option<ShortcutActivityMetadata>> {
        let computer = self.computer()?;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let Some(activity) = self.activity_info_on(&computer, caller, Some(component), 0x000c_2280, user)?
            else { return Ok(None); };
        let name = String::from_utf16(&component.packageName)
            .map_err(|_| native("Shortcut generated activity package is not scalar"))?;
        let class = String::from_utf16(&component.className)
            .map_err(|_| native("Shortcut generated activity class is not scalar"))?;
        let package = computer.state.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?
            .package(&name).ok_or_else(|| native("ActivityInfo lost same-Computer manifest"))?;
        let component = package.components.iter().find(|component|
            component.kind == ComponentKind::Activity && component.class_name == class)
            .ok_or_else(|| native("ActivityInfo lost same-Computer declaration"))?;
        use crate::native_package_state::manifest::ManifestMetaDataValue as Value;
        use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeServiceMetaData::NativeServiceMetaData;
        let metadata = component.meta_data.iter().map(|(name, value)| {
            let (kind, text, bits) = match value {
                Value::String(value) => (0, value.clone(), 0),
                Value::Boolean(value) => (1, String::new(), i64::from(*value)),
                Value::Integer(value) => (2, String::new(), i64::from(*value)),
                Value::FloatBits(value) => (3, String::new(), i64::from(*value)),
                Value::Resource(value) => (4, String::new(), i64::from(*value)),
            };
            NativeServiceMetaData { name: name.clone(), kind, text, bits }
        }).collect();
        Ok(Some(ShortcutActivityMetadata { activity, metadata }))
    }

    /// Original PMI.filterAppAccess for the callback's captured app UID. There is no public
    /// PackageManager permission preamble and no previous query's Computer is retained here.
    pub fn is_package_visible(&self, caller: i32, package: &str, user: i32,
        filter_uninstalled: bool) -> Result<bool> {
        let computer = self.computer()?;
        computer.state.visibility().map_err(original)?.filter_app_access(package, caller,
            user as u32, filter_uninstalled).map(|filtered| !filtered).map_err(CallbackFailure::new)
    }

    /// Original registerInstalledLoadingProgressCallback prefix. A missing/fully-loaded
    /// package rejects registration before mIncrementalManager/getBinder is consulted. A false
    /// result means the actual Incremental registration branch is still required, not success.
    pub fn loading_progress_registration_rejected(&self, package: &str, user: i32) -> Result<bool> {
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let state = self.incremental_states_info(&package.to_utf16_vec(), caller, user)?;
        let Some(state) = state else { return Ok(true); };
        if !state.loading {
            native_framework::native_log_output::warning_nullable(native_framework::native_log_output::SYSTEM,
                Some(&"PackageManager".to_utf16_vec()),
                Some(&"Failed registering loading progress callback. Package is fully loaded."
                    .to_utf16_vec()))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// IPackageManager.getPackageUid, preserving its user/flag/permission preamble even for a
    /// null or ill-formed UTF-16 key. The service owns the original RemoteException catch.
    pub fn package_uid(&self, package: Option<&[u16]>, flags: i64, user: i32) -> Result<i32> {
        let computer = self.computer()?;
        let decoded = package.map(String::from_utf16).transpose();
        // XML package names cannot contain an unpaired surrogate. A malformed, non-null key
        // misses the same maps as null, after running the original Computer preamble.
        super::package_binder::get_package_uid_flags(&computer, &self.metadata,
            decoded.as_ref().ok().and_then(|name| name.as_deref()), user, flags).map_err(original)
    }

    fn component_flags(sources: &PackageMetadataQuerySources, mut flags: u32, user: u32) -> Result<u32> {
        if flags & DIRECT_BOOT == 0 {
            flags |= MATCH_DIRECT_BOOT_AWARE;
            if (sources.user_is_unlocking_or_unlocked)(user).map_err(native)? {
                flags |= MATCH_DIRECT_BOOT_UNAWARE;
            }
        }
        Ok(flags)
    }

    /// PMI.queryIntentActivities for the original MAIN/LAUNCHER and CREATE_SHORTCUT reads.
    /// Results retain ComponentResolver's ordering and same-Computer Info generation.
    #[allow(clippy::too_many_arguments)] // Preserve the original caller/query fields.
    pub fn query_activities(&self, filter_uid: i32, action: &str, category: Option<&str>,
        package: Option<&[u16]>, component: Option<&NativeComponent>, flags: u32,
        user: i32) -> Result<Vec<NativeActivityInfo>> {
        let computer = self.computer()?;
        let sources = sources(&self.metadata)?;
        let Ok(user_id) = u32::try_from(user) else { return Ok(Vec::new()); };
        if !sources.users.exists(user_id).map_err(native)? { return Ok(Vec::new()); }
        let snapshot = &computer.state;
        let visibility = snapshot.visibility().map_err(original)?;
        let instant = visibility.caller(filter_uid).map_err(CallbackFailure::new)?.is_instant_app();
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        super::computer::installed_applications::enforce_cross_user(&sources, caller, user, false,
            "query intent activities").map_err(original)?;
        // updateFlagsForResolve on these non-web/non-camera, non-start intents strips the
        // instant visibility bits for an ordinary caller. A real instant-app query needs its
        // own original branch, not ordinary results under a substituted system identity.
        if instant { return Err(native("LauncherApps instant-app activity query is not paired")); }
        let flags = if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags | 0x0010_0000 // Original updateFlagsForResolve: MATCH_SYSTEM_ONLY.
        } else { flags };
        let flags = Self::component_flags(&sources, flags & !0x0380_0000, user_id)?;
        if let Some(component) = component {
            // queryIntentActivities calls this SAME Computer's public getActivityInfo, whose
            // filter caller is Binder.getCallingUid; the explicit trusted filter UID is then
            // applied at queryIntentActivities' normal post-resolution visibility check.
            let info = self.activity_info_on(&computer, caller, Some(component), flags, user)?;
            let Some(info) = info else { return Ok(Vec::new()); };
            let Ok(package) = String::from_utf16(&info.component.packageName) else {
                return Err(native("Generated ActivityInfo package key is malformed"));
            };
            if info.applicationInfo.privateFlags & (1 << 7) != 0 && flags & 0x0080_0000 == 0
                || visibility.filter_app_access(&package, filter_uid, user_id, false)
                    .map_err(CallbackFailure::new)? { return Ok(Vec::new()); }
            return Ok(vec![info]);
        }
        let package = match package.map(String::from_utf16).transpose() {
            Ok(package) => package,
            Err(_) => return Ok(Vec::new()),
        };
        let mut intent = IntentQuery { action: Some(action.to_owned()), package_name: package,
            ..Default::default() };
        if let Some(category) = category { intent.categories.insert(category.to_owned()); }
        let restrictions = snapshot.user_states.registry(user_id)
            .ok_or_else(|| native("Package user restrictions missing"))?;
        if intent.package_name.is_none() && restrictions.has_matching_cross_profile_filter(&intent) {
            return Err(native("LauncherApps matching cross-profile activity forwarding is not paired"));
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| native("Package AppsFilter missing"))?;
        let rows = ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states,
            apps_filter).query(&ComponentQuery { intent, kind: ComponentKind::Activity, flags,
                user_id, calling_uid: filter_uid });
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            if user_id != 0 && row.component_flags & 0x2000_0000 != 0 { continue; }
            if visibility.filter_component_access(&row.package_name, &row.class_name,
                ComponentKind::Activity, filter_uid, user_id).map_err(CallbackFailure::new)? {
                continue;
            }
            let package = manifests.package(&row.package_name)
                .ok_or_else(|| native("Resolved Activity lost its same-Computer package"))?;
            let activity = package.components.iter().find(|component|
                component.kind == ComponentKind::Activity && component.class_name == row.class_name)
                .ok_or_else(|| native("Resolved Activity lost its declaration"))?;
            if activity.split_name.as_deref().map_or(false, |split| !package.split_code_paths.contains_key(split)) {
                return Err(native("LauncherApps dynamic-split installer substitution is not paired"));
            }
            result.push(generate_activity(snapshot, &row.package_name, activity, flags, user_id)?);
        }
        Ok(result)
    }

    /// Computer.getActivityInfoInternal's actual per-component lookup; no Intent filter is
    /// applied to this read and no second Package lookup is used to build its ApplicationInfo.
    pub fn activity_info(&self, filter_uid: i32, component: Option<&NativeComponent>,
        flags: u32, user: i32) -> Result<Option<NativeActivityInfo>> {
        let computer = self.computer()?;
        self.activity_info_on(&computer, filter_uid, component, flags, user)
    }

    fn activity_info_on(&self, computer: &super::computer::Computer, filter_uid: i32,
        component: Option<&NativeComponent>, flags: u32, user: i32)
        -> Result<Option<NativeActivityInfo>> {
        let sources = sources(&self.metadata)?;
        let Ok(user_id) = u32::try_from(user) else { return Ok(None); };
        if !sources.users.exists(user_id).map_err(native)? { return Ok(None); }
        let flags = Self::component_flags(&sources, flags, user_id)?;
        let transaction = BinderTransactionContext::capture();
        let caller = transaction.calling_uid() as i32;
        let recents = if (sources.is_caller_recents)(caller).map_err(native)? {
            let _identity = BinderCallingIdentity::clear();
            (sources.current_user_id)().map_err(original)? == caller / 100_000
                && sources.users.is_same_profile_group(transaction.calling_uid() / 100_000,
                    user_id).map_err(native)?
        } else { false };
        if !recents {
            super::computer::installed_applications::enforce_cross_user(&sources, caller, user, false,
                "get activity info").map_err(original)?;
        }
        let Some(component) = component else { return Ok(None); };
        let (Ok(package), Ok(class)) = (String::from_utf16(&component.packageName),
            String::from_utf16(&component.className)) else { return Ok(None); };
        let snapshot = &computer.state;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?;
        let Some(manifest) = manifests.package(&package) else { return Ok(None); };
        let Some(activity) = manifest.components.iter().find(|component|
            component.kind == ComponentKind::Activity && component.class_name == class)
            else { return Ok(None); };
        let Some(setting) = snapshot.settings.package(&package) else { return Ok(None); };
        let restrictions = snapshot.user_states.registry(user_id)
            .ok_or_else(|| native("Package user restrictions missing"))?;
        if !package_is_available(restrictions, &package, restrictions.state(&package), setting.is_system(), flags)
            || flags & 0x0010_0000 != 0 && !setting.is_system()
            || !component_matches_user_state(restrictions, &package, activity, manifest.application_enabled.unwrap_or(true), flags)
            || snapshot.visibility().map_err(original)?.filter_component_access(&package, &class,
                ComponentKind::Activity, filter_uid, user_id).map_err(CallbackFailure::new)? {
            return Ok(None);
        }
        Ok(Some(generate_activity(snapshot, &package, activity, flags, user_id)?))
    }

    /// Same lookup as original getApplicationInfo, including signed Java int-to-long flags.
    pub fn application_info(&self, filter_uid: i32, package: Option<&[u16]>, flags: i64,
        user: i32) -> Result<Option<NativeApplicationInfo>> {
        let computer = self.computer()?;
        let lookup = super::package_binder::lookup_application_info_in_snapshot(computer,
            &self.metadata, package, flags, filter_uid, user).map_err(original)?;
        lookup.map(|lookup| generate_application(&lookup.snapshot.state, &lookup.name, flags as u32,
            lookup.user)).transpose()
    }

    /// getPackageInfo(MATCH_DIRECT_BOOT_AWARE|UNAWARE).applicationInfo.enabled. Its permission
    /// preamble and repeated generation checks differ from getApplicationInfo; do not replace
    /// this with the AppInfo lookup or its additional Recents exemption.
    pub fn package_enabled(&self, filter_uid: i32, package: Option<&[u16]>, flags: u32,
        user: i32) -> Result<Option<bool>> {
        let computer = self.computer()?;
        let sources = sources(&self.metadata)?;
        let Ok(user_id) = u32::try_from(user) else { return Ok(None); };
        if !sources.users.exists(user_id).map_err(native)? { return Ok(None); }
        let flags = Self::component_flags(&sources, flags, user_id)?;
        let binder_uid = BinderTransactionContext::capture().calling_uid() as i32;
        super::computer::installed_applications::enforce_cross_user(&sources, binder_uid,
            user, false, "get package info").map_err(original)?;
        let Some(package) = package else { return Ok(None); };
        let Ok(package) = String::from_utf16(package) else { return Ok(None); };
        let snapshot = &computer.state;
        let name = snapshot.resolve_internal_package_name(&package, None, binder_uid).map_err(native)?;
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        let Some(manifest) = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?
            .package(&name) else { return Ok(None); };
        if snapshot.active_apex_manifests.as_ref().map_or(false, |packages| packages.package(&name).is_some())
            || snapshot.filter_shared_library_metadata(&name, filter_uid, user_id).map_err(native)? {
            return Ok(None);
        }
        let visibility = snapshot.visibility().map_err(original)?;
        if visibility.filter_app_access(&name, filter_uid, user_id, false).map_err(CallbackFailure::new)? {
            return Ok(None);
        }
        // generatePackageInfo repeats User.exists and shouldFilterApplication with Binder UID.
        if !sources.users.exists(user_id).map_err(native)?
            || visibility.filter_app_access(&name, binder_uid, user_id, false).map_err(CallbackFailure::new)? {
            return Ok(None);
        }
        let default_state = crate::native_package_state::user_state::PackageUserStateRegistry::default();
        let state = snapshot.user_states.registry(user_id).unwrap_or(&default_state);
        if !state.state(&name).installed && snapshot.visibility_state.is_hidden_until_installed(&name)
            || !package_is_available(state, &name, state.state(&name), setting.is_system(), flags) {
            return Ok(None);
        }
        Ok(Some(application_enabled(state, &name, manifest.application_enabled.unwrap_or(true), flags)))
    }

    /// Original getComponentEnabledSetting permission preamble is outside identity clearing.
    pub fn component_enabled_setting(&self, caller: i32, component: Option<&NativeComponent>,
        user: i32) -> Result<i32> {
        let computer = self.computer()?;
        let sources = sources(&self.metadata)?;
        super::computer::installed_applications::enforce_cross_user(&sources, caller, user, false,
            "getComponentEnabled").map_err(original)?;
        let Some(component) = component else { return Ok(0); };
        let Ok(user_id) = u32::try_from(user) else { return Ok(2); };
        if !sources.users.exists(user_id).map_err(native)? { return Ok(2); }
        let decoded = String::from_utf16(&component.packageName).ok()
            .zip(String::from_utf16(&component.className).ok());
        let unknown = || {
            let mut message = "Unknown component: ComponentInfo{".to_utf16_vec();
            message.extend_from_slice(&component.packageName);
            message.push('/' as u16);
            message.extend_from_slice(&component.className);
            message.push('}' as u16);
            native_framework::native_throwable_sdk::illegal_argument_message(Some(&message))
        };
        let Some((package, class)) = decoded else { return Err(unknown()); };
        let snapshot = &computer.state;
        if snapshot.settings.package(&package).is_none() || snapshot.visibility().map_err(original)?
            .filter_app_access(&package, caller, user_id, true).map_err(CallbackFailure::new)? {
            return Err(unknown());
        }
        let state = snapshot.user_states.registry(user_id)
            .ok_or_else(|| native("Package user restrictions missing"))?;
        Ok(if state.enabled_components(&package).iter().any(|name| name == &class) { 1 }
            else if state.disabled_components(&package).iter().any(|name| name == &class) { 2 }
            else { 0 })
    }

    /// Original getPackageStateForInstalledAndFiltered, followed by the same record's fields.
    pub fn incremental_states_info(&self, package: &[u16], caller: i32, user: i32)
        -> Result<Option<LauncherIncrementalStates>> {
        let computer = self.computer()?;
        let snapshot = &computer.state;
        let Ok(package) = String::from_utf16(package) else { return Ok(None); };
        let binder_uid = BinderTransactionContext::capture().calling_uid() as i32;
        let name = snapshot.resolve_internal_package_name(&package, None, binder_uid).map_err(native)?;
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        if snapshot.visibility().map_err(original)?.filter_app_access(&name, caller, user as u32, true)
            .map_err(CallbackFailure::new)? { return Ok(None); }
        Ok(Some(LauncherIncrementalStates { loading: setting.is_loading(),
            progress: setting.loading_progress(), completed_time: setting.loading_completed_time() }))
    }

    /// Original getPackage(...).getRequestedPermissions().isEmpty() at its own snapshot point.
    pub fn package_requests_permissions(&self, package: &[u16]) -> Result<bool> {
        let computer = self.computer()?;
        let snapshot = &computer.state;
        let Ok(package) = String::from_utf16(package) else { return Ok(false); };
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let name = snapshot.resolve_internal_package_name(&package, None, caller).map_err(native)?;
        Ok(snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?
            .package(&name).map_or(false, |package| !package.requested_permissions.is_empty()))
    }

    /// Original Computer.canQueryPackage for installer sessions, including the absent target
    /// branch and same shared-user membership order. Null target is not an empty package key.
    pub fn can_query_package(&self, caller: i32, package: Option<&[u16]>) -> Result<bool> {
        let computer = self.computer()?;
        can_query_package_on_computer(&computer, &self.metadata, caller, package)
    }

    /// Original foreach-installed-package used by onStart. It does not infer loading from
    /// path names or callback availability. Incremental state is queried separately by caller.
    pub fn for_each_installed_package(&self, user: i32,
        action: &mut dyn FnMut(&[u16]) -> Result<()>) -> Result<()> {
        let computer = self.computer()?;
        let snapshot = &computer.state;
        for (name, _) in snapshot.settings.packages_in_array_map_order() {
            let package = snapshot.manifests.as_ref().and_then(|packages| packages.package(name))
                .or_else(|| snapshot.active_apex_manifests.as_ref().and_then(|packages| packages.package(name)))
                ;
            if let Some(package) = package.filter(|_| snapshot.user_states.state(user as u32, name)
                .unwrap_or_default().installed) {
                // Same Computer remains retained across the original consumer.accept call.
                // The consumer's separate PMI calls select their own snapshots at that point.
                action(&package.package_name.to_utf16_vec())?;
            }
        }
        Ok(())
    }

    /// Installed ApplicationInfo values use the very same Computer that selected the rows.
    /// The original flags=0 consumer does not include uninstalled/settings-only applications.
    pub fn installed_applications(&self, caller: i32, flags: u32, user: i32)
        -> Result<Vec<NativeApplicationInfo>> {
        let computer = self.computer()?;
        if flags != 0 { return Err(native("LauncherApps installed ApplicationInfo flags are not paired")); }
        let snapshot = &computer.state;
        computer.installed_applications_project(&self.metadata, 0, user, caller, |name, _|
            generate_application(snapshot, name, flags, user as u32)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)).map_err(original)
    }
}

fn generate_activity(snapshot: &PackageSnapshot, name: &str, activity: &ManifestComponent,
    flags: u32, user: u32) -> Result<NativeActivityInfo> {
    let application = generate_application(snapshot, name, flags, user)?;
    let (label, icon) = snapshot.user_states.component_presentation(user, name, &activity.class_name,
        activity.non_localized_label.as_deref(), activity.activity_icon_resource_id as i32);
    Ok(NativeActivityInfo { component: NativeComponent { packageName: application.packageName.clone(),
        className: activity.class_name.to_utf16_vec() }, userId: user as i32,
        uid: application.uid, enabled: activity.enabled, exported: activity.exported,
        directBootAware: activity.direct_boot_aware, flags: activity.flags as i32,
        labelResourceId: activity.label_resource_id as i32,
        nonLocalizedLabel: label,
        iconResourceId: icon, applicationInfo: application,
        ..Default::default() })
}

/// Same PackageInfoUtils flags/enabled projection for the original ApplicationInfo
/// Binder value. No new snapshot, resource generation, cache or construction time.
pub(crate) fn application_observables(snapshot: &PackageSnapshot, name: &str, flags: u32, user: u32)
    -> Result<(i32, i32, bool)> {
    let setting = snapshot.settings.package(name).ok_or_else(|| native("ApplicationInfo lost PackageSetting"))?;
    let default_state = crate::native_package_state::user_state::PackageUserStateRegistry::default();
    let state = snapshot.user_states.registry(user).unwrap_or(&default_state);
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?;
    let source = super::activity_manager_consumer::application_info_flags(snapshot, setting, state, name);
    let manifest_enabled = manifests.package(name).map_or(true, |package| package.application_enabled.unwrap_or(true));
    Ok((source.public as i32, source.private as i32, application_enabled(state, name, manifest_enabled, flags)))
}

fn generate_application(snapshot: &PackageSnapshot, name: &str, flags: u32, user: u32)
    -> Result<NativeApplicationInfo> {
    let setting = snapshot.settings.package(name).ok_or_else(|| native("ApplicationInfo lost PackageSetting"))?;
    // ApplicationInfo's own constructor, at the original generation point, not a Frame decode.
    let create_timestamp = native_framework::native_handler_runtime::uptime_millis() as i64;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?;
    let default_state = crate::native_package_state::user_state::PackageUserStateRegistry::default();
    let state = snapshot.user_states.registry(user).unwrap_or(&default_state);
    let application_flags = super::activity_manager_consumer::application_info_flags(snapshot, setting, state, name);
    let Some(package) = manifests.package(name) else {
        return Ok(NativeApplicationInfo { packageName: name.to_utf16_vec(), userId: user as i32,
            uid: (user as i32).wrapping_mul(100_000).wrapping_add((setting.app_id() % 100_000) as i32),
            versionCode: setting.version_code(), flags: application_flags.public as i32,
            privateFlags: application_flags.private as i32, systemApp: setting.is_system(),
            // Computer.generatePackageInfo's settings-only new ApplicationInfo has enabled
            // initially true, followed by the same PackageInfoUtils.updateApplicationInfo.
            enabled: application_enabled(state, name, true, flags),
            updatedSystemApp: setting.is_updated_system_app(), createTimestamp: create_timestamp,
            ..Default::default() });
    };
    let enabled = application_enabled(state, name, package.application_enabled.unwrap_or(true), flags);
    let external_name = if package.static_shared_library_name.is_some() {
        &package.manifest_package_name
    } else { &package.package_name };
    Ok(NativeApplicationInfo { packageName: external_name.to_utf16_vec(), userId: user as i32,
        uid: (user as i32).wrapping_mul(100_000).wrapping_add((setting.app_id() % 100_000) as i32),
        versionCode: package.version_code, enabled, systemApp: setting.is_system(),
        updatedSystemApp: setting.is_updated_system_app(), suspended: state.state(name).suspended,
        // Only IncrementalStatesInfo's separate PMI call supplies loading state for a LAI.
        flags: application_flags.public as i32, privateFlags: application_flags.private as i32,
        targetSdkVersion: package.target_sdk_version, createTimestamp: create_timestamp,
        name: package.application_class_name.as_ref().map(|name| name.to_utf16_vec()),
        labelResourceId: package.application_label_resource_id as i32,
        nonLocalizedLabel: package.application_non_localized_label.as_ref().map(|label| label.to_utf16_vec()),
        iconResourceId: package.application_icon_resource_id as i32,
        applicationResources: Some(NativePackageManagerService::application_resource_fields_from_snapshot(
            snapshot, name, user).map_err(original)?), ..Default::default() })
}

/// Original PackageInfo generation only. The public Computer entry performs its own original
/// access/visibility/live-User checks before calling here; this helper never takes a new
/// snapshot or performs a later ApplicationInfo lookup. Both bulk and single-package readers
/// receive the ApplicationInfo generated at this exact point, including settings-only rows.
pub(crate) fn package_info_from_snapshot(snapshot: &PackageSnapshot, name: &str, flags: u32, user: u32)
    -> Result<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativePackageInfo::NativePackageInfo> {
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
        NativePackageInfo::NativePackageInfo, NativePackageApplicationInfo::NativePackageApplicationInfo};
    let setting = snapshot.settings.package(name).ok_or_else(|| native("PackageInfo lost PackageSetting"))?;
    let application = generate_application(snapshot, name, flags, user)?;
    let manifest = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?.package(name);
    let application_metadata = application_metadata(manifest, flags);
    let category = manifest.map_or_else(|| snapshot.fallback_application_category(name),
        |manifest| snapshot.application_category(manifest, setting));
    let package_name = String::from_utf16(&application.packageName)
        .map_err(|_| native("PMS generated package name has no original scalar XML spelling"))?;
    Ok(NativePackageInfo { packageName: package_name.clone(), versionCode: application.versionCode,
        versionName: manifest.and_then(|package| package.version_name.clone()),
        lastUpdateTime: setting.last_update_time_millis(), applicationMetadata: application_metadata,
        systemApp: setting.is_system(), restrictedAccountType: manifest.and_then(|package|
            package.restricted_account_type.clone()),
        applicationInfo: Some(NativePackageApplicationInfo {
            name: manifest.and_then(|package| package.application_class_name.clone()),
            packageName: Some(package_name), targetSdkVersion: application.targetSdkVersion,
            uid: application.uid, flags: application.flags, privateFlags: application.privateFlags,
            category,
            enabled: application.enabled, createTimestamp: application.createTimestamp,
            labelResourceId: application.labelResourceId, nonLocalizedLabel: application.nonLocalizedLabel,
            iconResourceId: application.iconResourceId, applicationResources: application.applicationResources }) })
}

pub(crate) fn application_metadata(manifest: Option<&PackageManifest>, flags: u32)
    -> Option<Vec<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeServiceMetaData::NativeServiceMetaData>>> {
    use crate::native_package_state::manifest::ManifestMetaDataValue as Value;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeServiceMetaData::NativeServiceMetaData;
    let manifest = manifest.filter(|package| flags & 0x80 != 0 && !package.application_meta_data.is_empty())?;
    Some(manifest.application_meta_data.iter().map(|(name, value)| {
        let (kind, text, bits) = match value {
            Value::String(value) => (0, value.clone(), 0),
            Value::Boolean(value) => (1, String::new(), i64::from(*value)),
            Value::Integer(value) => (2, String::new(), i64::from(*value)),
            Value::FloatBits(value) => (3, String::new(), i64::from(*value)),
            Value::Resource(value) => (4, String::new(), i64::from(*value)),
        };
        Some(NativeServiceMetaData { name: name.clone(), kind, text, bits })
    }).collect())
}

/// Same ComputerEngine.canQueryPackage body for both LA reads and PIS's original callback
/// batch. The caller owns the actual snapped Computer; this function never re-reads live state
/// or compares a write receipt after a callback has synchronously changed Package state.
pub(crate) fn can_query_package_on_computer(computer: &super::computer::Computer,
    metadata: &MetadataSources, caller: i32, package: Option<&[u16]>) -> Result<bool> {
    if caller == 0 || package.is_none() { return Ok(true); }
    let snapshot = &computer.state;
    let app_id = (caller % 100_000) as u32;
    let names = snapshot.settings.active_package_names_for_app_id_in_membership_order(app_id)
        .collect::<Vec<_>>();
    if names.is_empty() { return Ok(false); }
    let decoded = String::from_utf16(package.unwrap()).ok();
    let target_uid = super::package_binder::get_package_uid_flags(computer, metadata,
        decoded.as_deref(), caller / 100_000, 0).map_err(original)?;
    if target_uid != -1 {
        for name in snapshot.settings.active_package_names_for_app_id_in_membership_order(
            (target_uid % 100_000) as u32) {
            if !snapshot.visibility().map_err(original)?.filter_app_access(&name, caller,
                (caller / 100_000) as u32, false).map_err(CallbackFailure::new)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let Some(target) = decoded else { return Ok(false); };
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| native("Package manifests missing"))?;
    let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| native("Package AppsFilter missing"))?;
    for name in names.into_iter().rev() {
        if let Some(package) = manifests.package(&name) {
            if apps_filter.can_query_package(package, &target) { return Ok(true); }
        }
    }
    Ok(false)
}

fn application_enabled(state: &crate::native_package_state::user_state::PackageUserStateRegistry,
    name: &str, manifest_enabled: bool, flags: u32) -> bool {
    crate::native_package_state::component_resolver::application_info_enabled(state, name, manifest_enabled, flags)
}
