// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific Binder facade published under API-34's `package` ServiceManager name.
//!
//! The mature `IPackageManagerNative` endpoint remains a distinct `package_native` Binder.  This
//! facade exposes Package identity and declaration metadata consumed by the Native runtime;
//! it is not a Java `IPackageManager` signature mirror.

use crate::native_package_state::settings::CertificateBytes;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{CoreQueryCaller, PackageSnapshot, PackageSnapshotAuthority, PER_USER_RANGE};
use super::resource_ids;
use binder::{ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use std::sync::{Arc, Mutex};
#[path = "service_queries.rs"]
mod service_queries;
#[path = "widget_receiver_queries.rs"]
mod widget_receiver_queries;
#[path = "property_receiver.rs"]
mod property_receiver;
#[path = "search_queries.rs"]
mod search_queries;
#[path="home_queries.rs"] mod home_queries;
#[path = "intent_activity_options.rs"]
mod intent_activity_options;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    INativePackageManager::INativePackageManager,
    NativeActivityOption::NativeActivityOption,
    NativeActivityOptionIntent::NativeActivityOptionIntent,
    NativeActivityOptionsSlice::NativeActivityOptionsSlice,
    NativeAppOpsActivityRecognizerService::NativeAppOpsActivityRecognizerService,
    NativeAppStandbyInstalledApplication::NativeAppStandbyInstalledApplication,
    NativeAppStandbyInstalledPackage::NativeAppStandbyInstalledPackage,
    NativeApplicationResources::NativeApplicationResources,
    NativeBinderCallsStatsPackage::NativeBinderCallsStatsPackage,
    NativeKeyboardLayoutReceiver::NativeKeyboardLayoutReceiver,
    NativePackageDeclaredPermissions::NativePackageDeclaredPermissions,
    NativePackageIdentity::NativePackageIdentity,
    NativePackageInfo::NativePackageInfo,
    NativePackagePermissionDeclaration::NativePackagePermissionDeclaration,
    NativeProviderComponent::NativeProviderComponent,
    NativeStatsdPackageInfo::NativeStatsdPackageInfo,
    NativeUsageInstalledPackageInfo::NativeUsageInstalledPackageInfo,
    NativeInstalledPackageInfo::NativeInstalledPackageInfo,
    NativeSmsApplicationComponent::NativeSmsApplicationComponent,
};

const MATCH_UNINSTALLED_PACKAGES: i64 = 0x0000_2000;
const MATCH_ANY_USER: i64 = 0x0040_0000;
const MATCH_KNOWN_PACKAGES: i64 = MATCH_UNINSTALLED_PACKAGES | MATCH_ANY_USER;

/// Original ApplicationInfo resource projection from the already-selected Computer.
/// This uses that retained snapshot, not another Package lookup or asset cache.
pub(crate) fn application_resources_from_snapshot(snapshot: &PackageSnapshot,
    authority: &PackageSnapshotAuthority, package_name: &str, user: u32, caller: i32)
    -> binder::Result<NativeApplicationResources> {
    let setting = snapshot.settings.package(package_name)
        .ok_or_else(|| illegal_state("ApplicationInfo lost PackageSetting"))?;
    let manifest = snapshot.manifests.as_ref()
        .ok_or_else(|| illegal_state("ApplicationInfo manifest authority unavailable"))?
        .package(package_name)
        .ok_or_else(|| illegal_state("ApplicationInfo lost manifest"))?;
    let paths = super::activity_manager_consumer::loaded_package_facts(
        package_name, manifest, setting.has_shared_user(), setting.volume_uuid(), user)
        .map_err(illegal_state)?;
    let query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
        package_name, user, caller, Some(snapshot.generation))
        .map_err(illegal_state)?;
    let assets = super::resource_assets_consumer::resource_assets_for_resolved_application(
        snapshot, authority, &query).map_err(illegal_state)?;
    let base_configuration_splits = if assets.isolated_split_loading()
        && !assets.splits().is_empty() {
        Some(assets.split_dependencies().iter()
            .find(|node| node.asset_index() == 0)
            .ok_or_else(|| illegal_state("ApplicationInfo lacks base split dependency"))?
            .configuration_asset_indices().iter()
            .map(|index| i32::try_from(*index)
                .map_err(|_| illegal_state("ApplicationInfo split index overflow")))
            .collect::<binder::Result<Vec<_>>>()?)
    } else { None };
    Ok(NativeApplicationResources {
        packageName: package_name.to_owned(),
        uid: assets.uid() as i32,
        targetSdkVersion: manifest.target_sdk_version,
        requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
        compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
        largestWidthLimitDp: manifest.largest_width_limit_dp,
        packageGeneration: snapshot.generation as i64,
        debuggable: manifest.debuggable,
        dataDir: Some(paths.data_dir),
        credentialProtectedDataDir: paths.credential_protected_data_dir,
        deviceProtectedDataDir: paths.device_protected_data_dir,
        defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
        baseResourcePath: assets.base_resource_path().to_owned(),
        splitResourcePaths: assets.splits().iter()
            .map(|split| split.resource_path().to_owned()).collect(),
        sharedLibraryFiles: assets.shared_library_resource_paths().to_vec(),
        overlayPaths: assets.overlay_paths()
            .map(|paths| paths.overlay_paths().iter().cloned().map(Some).collect()),
        baseConfigurationSplits: base_configuration_splits,
    })
}

/// Original User, Context and Permission references used by Package metadata generation.
/// These are live calls, not copied user/permission state or an alternate query authority.
#[derive(Clone)]
pub struct PackageMetadataQuerySources {
    /// PMS's same Context RoleManager lookup; the Binder method clears identity before this call.
    pub wellbeing_package: Arc<dyn Fn() -> binder::Result<Option<String>> + Send + Sync>,
    /// Live ActivityTaskManagerInternal.isCallerRecents decision, never a copied recents UID.
    pub is_caller_recents: Arc<dyn Fn(i32) -> Result<bool, String> + Send + Sync>,
    /// Original AMS checked current-or-target user query, with live Binder identity.
    pub current_user_id: Arc<dyn Fn() -> binder::Result<i32> + Send + Sync>,
    /// UserManagerInternal.exists, including partial/pre-created users.
    pub users: crate::native_user_client::UserSnapshotAuthority,
    /// Same User owner unlocking/stopping/Storage-key path used by updateFlagsForPackage.
    pub user_is_unlocking_or_unlocked: Arc<dyn Fn(u32) -> Result<bool, String> + Send + Sync>,
    /// Same DefaultAppProvider profile-parent/Role HOME query, on each Home call.
    pub default_home_package: Arc<dyn Fn(i32) -> binder::Result<Option<String>> + Send + Sync>,
    /// PMS Context Settings.Global.DEVICE_PROVISIONED for original preferred-activity selection.
    pub device_provisioned: Arc<dyn Fn() -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>
        + Send + Sync>,
    /// PMS's original system Context; caller identity is captured by ContextImpl at the call.
    pub check_calling_or_self_permission: Arc<dyn Fn(&str) -> binder::Result<i32> + Send + Sync>,
    /// Same PMS Context PermissionChecker preflight, after the original profile-group gate.
    pub check_interact_across_profiles_preflight:
        Arc<dyn Fn(i32, Option<&str>) -> binder::Result<i32> + Send + Sync>,
    /// getString on PMS's same live system Context, without a Package-owned resource cache.
    pub context_string: Arc<dyn Fn(u32) -> Result<String, String> + Send + Sync>,
    /// The existing PermissionManagerInternal installed/granted queries.
    pub permissions: Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>,
}

pub(crate) type MetadataSources = Arc<Mutex<Option<PackageMetadataQuerySources>>>;

/// ComputerEngine.getPackagesForUid on the caller's single retained snapshot.
pub(super) fn original_package_names_for_uid(snapshot: &PackageSnapshot, uid: i32, calling_uid: i32)
    -> binder::Result<Option<Vec<Option<String>>>> {
    let normalized_caller = snapshot
        .uid_owners
        .normalize_calling_uid(calling_uid)
        .map_err(|error| illegal_state(error.to_string()))?;
    let caller_app = normalized_caller % PER_USER_RANGE as i32;
    let caller_user = normalized_caller / PER_USER_RANGE as i32;
    let instant = snapshot
        .settings
        .shared_user_name(caller_app as u32)
        .is_none()
        && snapshot
            .settings
            .packages_in_array_map_order()
            .any(|(name, setting)| {
                setting.app_id() as i32 == caller_app
                    && snapshot
                        .user_states
                        .state(caller_user as u32, name)
                        .unwrap_or_default()
                        .instant_app
            });
    let user = uid / PER_USER_RANGE as i32; // Before SDK-sandbox appId substitution.
    let app = if super::is_sdk_sandbox_uid(uid) {
        snapshot
            .uid_owners
            .base_sdk_sandbox_uid()
            .map_err(|error| illegal_state(error.to_string()))?
            % PER_USER_RANGE as i32
    } else {
        uid % PER_USER_RANGE as i32
    };
    let Ok(app_id) = u32::try_from(app) else { return Ok(None); };
    let shared = snapshot.settings.shared_user_name(app_id).is_some();
    if shared && instant {
        return Ok(None);
    }
    let mut names = Vec::new();
    for name in snapshot
        .settings
        .package_names_in_persisted_order()
        .map_err(illegal_state)?
    {
        if snapshot
            .settings
            .package(&name)
            .map_or(true, |setting| setting.app_id() != app_id)
        {
            continue;
        }
        if !snapshot
            .user_states
            .state(user as u32, &name)
            .unwrap_or_default()
            .installed
        {
            continue;
        }
        // Computer.shouldFilterApplication's same-app early return, not a system-UID
        // exemption. Other identities continue through the original Package visibility.
        let sdk_client = super::is_sdk_sandbox_uid(calling_uid)
            && calling_uid - 10_000
                == user.wrapping_mul(PER_USER_RANGE as i32).wrapping_add(app);
        let same_app = sdk_client
            || if super::is_sdk_sandbox_uid(normalized_caller) {
                snapshot.uid_owners.sdk_sandbox_package_name() == Some(name.as_str())
            } else {
                caller_app == app
                    && snapshot
                        .manifests
                        .as_ref()
                        .and_then(|manifests| manifests.package(&name))
                        .is_some()
            };
        if !same_app
            && snapshot
                .visibility()?
                .filter_app_access(&name, calling_uid, user as u32, true)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            continue;
        }
        names.push(Some(name));
        if !shared {
            break;
        }
    }
    // ArrayUtils.trimToSize returns null for zero shared-UID members as well.
    Ok(if names.is_empty() { None } else { Some(names) })
}

/// ComputerEngine.getPackageUid with zero flags. The caller selects its Computer.
pub(crate) fn get_package_uid_zero_flags(
    computer: &super::computer::Computer,
    metadata: &MetadataSources,
    package_name: Option<&str>,
    user_id: i32,
) -> binder::Result<i32> {
    get_package_uid_flags(computer, metadata, package_name, user_id, 0)
}

pub(crate) fn get_package_uid_flags(computer: &super::computer::Computer, metadata: &MetadataSources,
    package_name: Option<&str>, user_id: i32, mut flags: i64) -> binder::Result<i32> {
    // ComputerEngine checks the User owner before reading Binder identity or updating flags.
    let Ok(user) = u32::try_from(user_id) else { return Ok(-1); };
    let sources = metadata
        .lock()
        .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
        .clone()
        .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
    if !sources.users.exists(user).map_err(illegal_state)? {
        return Ok(-1);
    }
    let caller = NativePackageManagerService::transaction_caller_uid()?;
    // ComputerEngine.updateFlagsForPackage retains explicit direct-boot flags supplied
    // by the caller; only the default selection consults the User owner.
    if flags & 0x0000_2000 != 0 && caller / PER_USER_RANGE as i32 == 0
        && sources.users.system_user_has_profile().map_err(illegal_state)? {
        flags |= 0x0040_0000;
    }
    if flags & 0x000c_0000 == 0 {
        let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        flags |= if unlocked { 0x000c_0000 } else { 0x0008_0000 };
    }
    if caller / PER_USER_RANGE as i32 != user_id
        && !matches!(caller, 0 | 1000)
        && (sources.check_calling_or_self_permission)(
            "android.permission.INTERACT_ACROSS_USERS_FULL",
        )? != 0
        && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")?
            != 0
    {
        let message = format!("getPackageUid: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
        return Err(security(message));
    }
    computer.package_uid_internal(package_name, flags, user_id, caller)
}

pub(crate) fn package_info_query_sources(
    metadata: &MetadataSources,
    user_id: i32,
) -> binder::Result<Option<PackageMetadataQuerySources>> {
    let sources = metadata
        .lock()
        .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
        .clone()
        .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
    if user_id < 0
        || !sources
            .users
            .exists(user_id as u32)
            .map_err(illegal_state)?
    {
        return Ok(None);
    }
    (sources.user_is_unlocking_or_unlocked)(user_id as u32).map_err(illegal_state)?;
    let caller = NativePackageManagerService::transaction_caller_uid()?;
    if caller / PER_USER_RANGE as i32 != user_id
        && !matches!(caller, 0 | 1000)
        && (sources.check_calling_or_self_permission)(
            "android.permission.INTERACT_ACROSS_USERS_FULL",
        )? != 0
        && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")?
            != 0
    {
        let message = format!("get package info: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
        return Err(Status::new_exception_str(
            ExceptionCode::SECURITY,
            Some(message),
        ));
    }
    Ok(Some(sources))
}

/// GET_PERMISSIONS-only original Computer path shared by Binder and PMI.
pub(crate) fn query_declared_permissions(
    authority: &PackageSnapshotAuthority,
    metadata: &MetadataSources,
    package: &str,
    filter_uid: Option<i32>,
    user: i32,
) -> binder::Result<Option<super::PackageDeclaredPermissions>> {
    let computer = authority
        .computer_snapshots
        .unfiltered(authority)
        .map_err(illegal_state)?;
    let filter_uid = match filter_uid {
        Some(uid) => uid,
        None => NativePackageManagerService::transaction_caller_uid()?,
    };
    let Some(sources) = package_info_query_sources(metadata, user)? else { return Ok(None); };
    PackageSnapshotAuthority::declared_permissions_body_after_access_check(
        &computer.state,
        package,
        user as u32,
        filter_uid,
        &sources.users,
        sources.permissions.as_ref(),
    )
    .map_err(illegal_state)
}

// One Computer query path for Binder and PackageManagerInternal consumers. The selected
// generation survives User/ATMS/Context calls without holding the Package owner lock.
pub(crate) struct ApplicationInfoLookup {
    // Retain the selected immutable Computer through the final metadata projection.
    pub snapshot: Arc<super::computer::Computer>,
    pub name: String,
    pub user: u32,
    pub caller: i32,
    pub framework_fallback: bool,
}

pub(crate) fn lookup_application_info(
    authority: &PackageSnapshotAuthority,
    metadata: &MetadataSources,
    package: Option<&str>,
    flags: i64,
    filter_uid: i32,
    user_id: i32,
) -> binder::Result<Option<ApplicationInfoLookup>> {
    let package = package.map(|value| value.to_utf16_vec());
    lookup_application_info_utf16(authority, metadata, package.as_deref(),
        flags, filter_uid, user_id)
}

pub(crate) fn lookup_application_info_utf16(
    authority: &PackageSnapshotAuthority,
    metadata: &MetadataSources,
    package: Option<&[u16]>,
    flags: i64,
    filter_uid: i32,
    user_id: i32,
) -> binder::Result<Option<ApplicationInfoLookup>> {
    // PMI.snapshot()/PMS.snapshotComputer() is evaluated before the Computer method.
    let computer = authority
        .computer_snapshots
        .for_application_info(authority)
        .map_err(illegal_state)?;
    lookup_application_info_in_snapshot(computer, metadata, package, flags, filter_uid, user_id)
}

/// ComputerEngine.getApplicationInfo on the Computer already selected by the
/// original caller. The generation is preserved across the same live preamble.
pub(crate) fn lookup_application_info_in_snapshot(
    computer: Arc<super::computer::Computer>,
    metadata: &MetadataSources,
    package: Option<&[u16]>,
    mut flags: i64,
    filter_uid: i32,
    user_id: i32,
) -> binder::Result<Option<ApplicationInfoLookup>> {
    let snapshot = &computer.state;
    let transaction = BinderTransactionContext::capture();
    let caller = transaction.calling_uid() as i32;
    let sources = metadata
        .lock()
        .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
        .clone()
        .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
    let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
    if !sources.users.exists(user).map_err(illegal_state)? {
        return Ok(None);
    }
    let is_recents_accessing_child_profiles = || -> binder::Result<bool> {
        if !(sources.is_caller_recents)(caller).map_err(illegal_state)? {
            return Ok(false);
        }
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let calling_user = transaction.calling_uid() / PER_USER_RANGE;
        Ok((sources.current_user_id)()? == calling_user as i32
            && sources
                .users
                .is_same_profile_group(calling_user, user)
                .map_err(illegal_state)?)
    };
    if flags & MATCH_ANY_USER != 0 {
        // updateFlagsForPackage evaluates Recents before enforcing MATCH_ANY_USER access,
        // even for system/root. Same-user requests still require permission unless Recents
        // exempts that requirement; cross-user requests always retain the permission check.
        let require_permission_when_same_user = !is_recents_accessing_child_profiles()?;
        if (require_permission_when_same_user || transaction.calling_uid() / PER_USER_RANGE != user)
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")?
                != 0
        {
            let message = format!("MATCH_ANY_USER flag requires INTERACT_ACROSS_USERS permission: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
            return Err(security(message));
        }
    } else if flags & MATCH_UNINSTALLED_PACKAGES != 0
        && transaction.calling_uid() / PER_USER_RANGE == 0
        && sources.users.system_user_has_profile().map_err(illegal_state)?
    {
        // Original updateFlagsForPackage adds ANY_USER for a system-user caller with a
        // profile. This is not the explicit-ANY_USER permission branch above.
        flags |= MATCH_ANY_USER;
    }
    if flags & 0x000c_0000 == 0 {
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
    }
    // Computer's second Recents query is deliberately live, after updateFlags, not the result
    // from MATCH_ANY_USER's earlier permission preamble.
    let recents = is_recents_accessing_child_profiles()?;
    if !recents
        && transaction.calling_uid() / PER_USER_RANGE != user
        && !matches!(caller, 0 | 1000)
        && (sources.check_calling_or_self_permission)(
            "android.permission.INTERACT_ACROSS_USERS_FULL",
        )? != 0
        && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")?
            != 0
    {
        let message = format!("get application info: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
        return Err(security(message));
    }
    // PlatformCompat's nullable package query still executes Computer's user/flags/cross-user
    // preamble. A null name then misses renamed/static-library and package maps and returns null.
    let Some(package) = package else { return Ok(None); };
    let package = match String::from_utf16(package) {
        Ok(package) => package,
        Err(_) => {
            // The XML/manifest-backed renamed, library and package keys cannot
            // contain an unpaired code unit. Do not replace it with U+FFFD or
            // skip the Computer preamble above. Preserve the same Native owner
            // completeness checks before this exact (non-null) key miss.
            if caller < 0 { return Err(illegal_state("negative Binder caller UID in Package name resolution")); }
            snapshot.shared_libraries.as_ref().ok_or_else(||
                illegal_state("Package shared-library authority is incomplete for name resolution"))?;
            snapshot.manifests.as_ref().ok_or_else(||
                illegal_state("Package manifest authority unavailable"))?;
            return Ok(None);
        }
    };
    // Name resolution uses Binder's caller, whereas visibility uses the independently supplied
    // filter UID. In particular PMI's Process.myUid() must not clear the original Binder caller.
    let name = snapshot
        .resolve_internal_package_name(&package, None, caller)
        .map_err(illegal_state)?;
    let manifests = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| illegal_state("Package manifest authority unavailable"))?;
    if manifests.package(&name).is_none() {
        if name == "android" || name == "system" {
            return Ok(Some(ApplicationInfoLookup {
                snapshot: computer,
                name: "android".to_owned(),
                user,
                caller,
                framework_fallback: true,
            }));
        }
        if flags & MATCH_UNINSTALLED_PACKAGES == 0 {
            return Ok(None);
        }
        // Computer.generateApplicationInfoFromSettings, then its settings-only
        // generatePackageInfo fallback, on this same Computer. Both repeat User.exists;
        // the latter visibility check uses the live Binder UID, not filterCallingUid.
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        if snapshot.packages.package(&name).is_some() {
            return Err(illegal_state("Active ApplicationInfo package lost its manifest"));
        }
        if snapshot.filter_shared_library_metadata(&name, filter_uid, user).map_err(illegal_state)?
            || snapshot.visibility()?.filter_app_access(&name, filter_uid, user, false)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            return Ok(None);
        }
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        let generation_caller = BinderTransactionContext::capture().calling_uid() as i32;
        if snapshot.visibility()?.filter_app_access(&name, generation_caller, user, false)
            .map_err(|error| illegal_state(error.to_string()))?
        {
            return Ok(None);
        }
        let state = snapshot.user_states.state(user, &name).unwrap_or_default();
        // generatePackageInfo adds ANY_USER for a system Setting. Its new, minimal
        // ApplicationInfo has hiddenUntilInstalled=false and no parsed resource paths.
        if flags & MATCH_ANY_USER == 0 && !setting.is_system() && !state.installed {
            return Ok(None);
        }
        return Ok(Some(ApplicationInfoLookup {
            snapshot: computer, name, user, caller, framework_fallback: false,
        }));
    }
    let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
    if snapshot
        .active_apex_manifests
        .as_ref()
        .map_or(false, |apex| apex.package(&name).is_some())
        || snapshot
            .filter_shared_library_metadata(&name, filter_uid, user)
            .map_err(illegal_state)?
        || snapshot
            .visibility()?
            .filter_app_access(&name, filter_uid, user, false)
            .map_err(|error| illegal_state(error.to_string()))?
    {
        return Ok(None);
    }
    // PackageInfoUtils.checkUseInstalledOrHidden precedes isMatchForSystemOnly. ANY_USER
    // bypasses installed/hidden availability, not the hidden-until-installed exception.
    let installed = snapshot.user_states.state(user, &name).unwrap_or_default().installed;
    let available = flags & MATCH_ANY_USER != 0
        || if flags & MATCH_UNINSTALLED_PACKAGES != 0 { installed }
            else { snapshot.user_states.is_available_for_installed_query(user, &name) };
    if !installed && snapshot.visibility_state.is_hidden_until_installed(&name)
        || !(available || setting.is_system() && flags & MATCH_KNOWN_PACKAGES != 0)
    {
        return Ok(None);
    }
    if flags & 0x0010_0000 != 0 && !setting.is_system() {
        return Ok(None);
    }
    Ok(Some(ApplicationInfoLookup {
        snapshot: computer,
        name,
        user,
        caller,
        framework_fallback: false,
    }))
}

/// Local PackageManagerInternal view; shares the Binder facade's live User dependency.
pub(crate) struct NativeSystemProviderMetadataSource {
    pub authority: PackageSnapshotAuthority,
    pub metadata: MetadataSources,
}

impl super::activity_manager_consumer::SystemContentProviderMetadataSource
    for NativeSystemProviderMetadataSource
{
    fn resolve_system_provider(
        &self,
        authority: &str,
    ) -> Result<Option<super::activity_manager_consumer::SystemContentProviderMetadata>, String>
    {
        let sources = self
            .metadata
            .lock()
            .map_err(|_| "Package metadata source lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package metadata sources missing before publication".to_owned())?;
        // ComputerEngine checks the original User owner before taking its Package snapshot.
        if !sources.users.exists(0)? {
            return Ok(None);
        }
        self.authority.system_provider_metadata(authority,
            crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE)
    }
}

/// API-34 ServiceManager name for Package's Native Framework facade.
pub const PACKAGE_SERVICE_NAME: &str = "package";

/// API-34 ServiceManager name for the mature `IPackageManagerNative` endpoint.
pub const PACKAGE_NATIVE_SERVICE_NAME: &str = "package_native";

/// Unpublished Binder adapter over Package's one live snapshot authority.
#[derive(Clone)]
pub(crate) struct NativePackageManagerService {
    authority: PackageSnapshotAuthority,
    abi_environment: Arc<super::PackageAbiEnvironment>,
    installer: super::PackageInstallerBinderHandoff,
    metadata: MetadataSources,
    protected_packages: super::PackageUninstallProtectedPackagesConsumer,
    // The same PMS PackageHandler; only its existing stateless executor is cloned.
    package_handler: super::PackageInstallHandlerExecutor,
    enabled_settings: Arc<super::enabled_settings::EnabledSettings>,
}

impl NativePackageManagerService {
    /// Original IPackageManagerBase.getPropertyAsUser with a null className.
    /// Uses one Computer for permission and filtering, then the live PackageProperty.
    pub(super) fn get_application_property(&self, property_name: Option<&[u16]>,
        package_name: Option<&[u16]>, user_id: i32)
        -> Result<Option<Arc<native_framework::native_package_manager_property::Property>>,
            native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        use native_framework::native_binder_failure_sdk::status_to_callback_failure as original;
        // The PMS overload's checks intentionally differ from public APM's order.
        let property_name = property_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_name = package_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let caller = Self::transaction_caller_uid().map_err(original)?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        let user = u32::try_from(user_id).map_err(|_| {
            let message: Vec<u16> = format!("Invalid userId {user_id}").to_utf16_vec();
            native_throwable_sdk::illegal_argument_message(Some(&message))
        })?;
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000) {
            let sources = self.metadata.lock()
                .map_err(|_| original(illegal_state("Package metadata source lock poisoned")))?
                .clone().ok_or_else(|| original(illegal_state("Package metadata sources missing")))?;
            if (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")
                .map_err(original)? != 0
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")
                    .map_err(original)? != 0 {
                let same_profile = {
                    let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                    sources.users.is_same_profile_group((caller / PER_USER_RANGE as i32) as u32, user)
                        .map_err(|error| original(illegal_state(error)))?
                };
                let granted = if same_profile {
                    let package = computer.package_for_uid_internal(caller).map_err(original)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    (sources.check_interact_across_profiles_preflight)(caller, Some(&package))
                        .map_err(original)? == 0
                } else { false };
                if !granted {
                    let profile = if same_profile { " or android.permission.INTERACT_ACROSS_PROFILES" } else { "" };
                    let message = format!("getPropertyAsUser: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS{profile} to access user {user_id}.");
                    let tag: Vec<u16> = "PackageManager".to_utf16_vec();
                    let text: Vec<u16> = message.to_utf16_vec();
                    let mut count = 0;
                    let failure = unsafe { native_framework::native_log_output::native_slog_sdk_warning(
                        tag.as_ptr(), tag.len(), text.as_ptr(), text.len(), &mut count) };
                    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
                    return Err(native_throwable_sdk::security_message(Some(&text)));
                }
            }
        }
        if computer.property_package_is_filtered(package_name, caller, user_id)? { return Ok(None); }
        self.authority.package_property.get_application_property(property_name, package_name)
    }
    /// Original ApplicationInfo fields for the reached APM.getResourcesForApplication(String)
    /// query. Projection does not open/validate APKs or select LoadedApk splits; those effects
    /// belong to the later Resources call. All shared-library entries remain in its full key.
    pub(crate) fn application_resource_fields_from_snapshot(snapshot: &PackageSnapshot,
        package_name: &str, user: u32) -> binder::Result<NativeApplicationResources> {
        Self::application_resource_fields_for_process(snapshot, package_name, user).map_err(illegal_state)
    }
    /// The original Package-generated fields, before the public Binder boundary assigns
    /// its Native metadata failure status. AMS does not reconstruct or flatten a Throwable.
    pub(crate) fn application_resource_fields_for_process(snapshot: &PackageSnapshot,
        package_name: &str, user: u32) -> Result<NativeApplicationResources, String> {
        let setting = snapshot.settings.package(package_name)
            .ok_or_else(|| "ApplicationInfo lost PackageSetting".to_owned())?;
        let manifest = snapshot.manifests.as_ref()
            .ok_or_else(|| "ApplicationInfo manifest authority unavailable".to_owned())?
            .package(package_name).ok_or_else(|| "ApplicationInfo lost manifest".to_owned())?;
        let paths = super::activity_manager_consumer::loaded_package_facts(package_name,
            manifest, setting.has_shared_user(), setting.volume_uuid(), user)?;
        let text_path = |path: &std::path::Path| path.to_str().map(str::to_owned)
            .ok_or_else(|| "ApplicationInfo non-UTF-8 path transport is unfinished".to_owned());
        let splits = super::resource_assets_consumer::ordered_split_assets(manifest)
            ?;
        let base_configuration_splits = if manifest.isolated_split_loading && !splits.is_empty() {
            let dependencies = super::resource_assets_consumer::split_dependencies(manifest, &splits)
                ?;
            Some(dependencies.iter().find(|node| node.asset_index() == 0)
                .ok_or_else(|| "ApplicationInfo lacks base split dependency".to_owned())?
                .configuration_asset_indices().iter().map(|index| i32::try_from(*index)
                    .map_err(|_| "ApplicationInfo split index overflow".to_owned()))
                .collect::<Result<Vec<_>, String>>()?)
        } else { None };
        let overlays = snapshot.user_states.registry(user)
            .ok_or_else(|| "ApplicationInfo user state unavailable".to_owned())?
            .all_overlay_paths(package_name);
        Ok(NativeApplicationResources {
            packageName: package_name.to_owned(),
            uid: user.wrapping_mul(PER_USER_RANGE).wrapping_add(setting.app_id()) as i32,
            targetSdkVersion: manifest.target_sdk_version,
            requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
            compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
            largestWidthLimitDp: manifest.largest_width_limit_dp,
            packageGeneration: snapshot.generation as i64, debuggable: manifest.debuggable,
            dataDir: Some(paths.data_dir), credentialProtectedDataDir: paths.credential_protected_data_dir,
            deviceProtectedDataDir: paths.device_protected_data_dir,
            defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
            baseResourcePath: text_path(&manifest.base_apk_path)?,
            splitResourcePaths: splits.iter().map(|split| split.resource_path().to_owned()).collect(),
            sharedLibraryFiles: setting.uses_library_files().iter().map(|path| text_path(path))
                .collect::<Result<Vec<_>, String>>()?,
            overlayPaths: overlays.as_ref().map(|paths|
                paths.overlay_paths().iter().cloned().map(Some).collect()),
            baseConfigurationSplits: base_configuration_splits,
        })
        }
    /// PackageInfoUtils' ApplicationInfo resource facts from the already-selected Computer
    /// snapshot. ProviderInfo.applicationInfo and getApplicationInfo share this producer; a
    /// Provider query must not re-enter PackageManager by package name after resolution.
    fn application_resources_from_snapshot(&self, snapshot: &PackageSnapshot,
        package_name: &str, user: u32, caller: i32)
        -> binder::Result<NativeApplicationResources> {
        application_resources_from_snapshot(snapshot, &self.authority, package_name, user, caller)
    }

    fn configured_system_service_package(&self, resource: u32) -> binder::Result<Option<String>> {
        // Java evaluates snapshot() before getPackageFromComponentString. Retain that
        // immutable generation, but never retain a Package data lock over the Context call.
        let snapshot = self.snapshot()?.clone();
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        let component = (sources.context_string)(resource).map_err(illegal_state)?;
        snapshot
            .ensure_system_package_name(super::flattened_component_package(&component))
            .map_err(illegal_state)
    }
    // ComputerEngine.getPackageInfoInternal entry for the existing GET_PERMISSIONS and
    // flags=0 projections. Neither asks for MATCH_ANY_USER/UNINSTALLED or explicit direct boot.
    fn package_info_query_sources(
        &self,
        user_id: i32,
    ) -> binder::Result<Option<PackageMetadataQuerySources>> {
        package_info_query_sources(&self.metadata, user_id)
    }

    pub(crate) fn new(
        authority: PackageSnapshotAuthority,
        abi_environment: Arc<super::PackageAbiEnvironment>,
        installer: super::PackageInstallerBinderHandoff,
        metadata: MetadataSources,
        protected_packages: super::PackageUninstallProtectedPackagesConsumer,
        package_handler: super::PackageInstallHandlerExecutor,
        enabled_settings: Arc<super::enabled_settings::EnabledSettings>,
    ) -> Self {
        Self {
            authority,
            abi_environment,
            installer,
            metadata,
            protected_packages,
            package_handler,
            enabled_settings,
        }
    }

    pub(crate) fn into_binder(self) -> Strong<dyn INativePackageManager> {
        use native_framework::native_package_uid_abi::{LocalPackage, DESCRIPTOR};
        use std::ffi::c_void;
        let local = Box::new(self.clone()); // Same live PMS snapshot/metadata authorities.
        let binder = binder::binder_impl::Binder::new(property_receiver::PackageManagerReceiver {
            service: self,
        });
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<NativePackageManagerService>()));
        }
        unsafe fn query_application_property(context: *mut c_void, name: Option<&[u16]>)
            -> native_framework::ApplicationPropertyQueryReference {
            let result = (*context.cast::<NativePackageManagerService>())
                .authority.query_application_property(name);
            native_framework::ApplicationPropertyQueryReference::from_original_result(
                Box::new(result))
        }
        unsafe fn direct_interface(binder: binder::SpIBinder) -> Strong<dyn INativePackageManager> {
            let binder = binder::binder_impl::Binder::<property_receiver::PackageManagerReceiver>::try_from(binder)
                .expect("same original local PMS Binder class");
            Strong::new(Box::new(property_receiver::DirectPackageInterface(binder)))
        }
        unsafe fn is_protected_broadcast(context: *mut c_void, action: Option<&[u16]>)
            -> binder::Result<bool> {
            (*context.cast::<NativePackageManagerService>()).authority
                .is_protected_broadcast_utf16(action).map_err(illegal_state)
        }
        unsafe fn get_application_property(context: *mut c_void, name: Option<&[u16]>,
            package: Option<&[u16]>, user: i32)
            -> native_framework::ApplicationPropertyQueryReference {
            let result = (*context.cast::<NativePackageManagerService>())
                .get_application_property(name, package, user);
            native_framework::ApplicationPropertyQueryReference::from_original_result(
                Box::new(result))
        }
        static TABLE: LocalPackage = LocalPackage {
            query_application_property,
            direct_interface,
            is_protected_broadcast,
            get_application_property,
        };
        assert!(unsafe {
            native_framework::native_framework_binder_client::attach_interface(
                &binder.as_binder(),
                DESCRIPTOR,
                Box::into_raw(local).cast(),
                (&TABLE as *const LocalPackage).cast(),
                release,
            )
        });
        Strong::new(Box::new(property_receiver::DirectPackageInterface(binder)))
    }

    fn transaction_caller_uid() -> binder::Result<i32> {
        i32::try_from(BinderTransactionContext::capture().calling_uid())
            .map_err(|_| illegal_state("Binder caller UID exceeds Android's signed UID range"))
    }

    fn snapshot(&self) -> binder::Result<std::sync::RwLockReadGuard<'_, PackageSnapshot>> {
        self.authority
            .snapshot
            .read()
            .map_err(|_| illegal_state("Package snapshot read lock poisoned"))
    }

    fn update_component_label_icon(&self, package: Option<&str>, class: Option<&str>,
        label: Option<Vec<u16>>, icon: Option<i32>, user: i32) -> binder::Result<()> {
        let (Some(package), Some(class)) = (package, class) else {
            return Err(illegal_argument("Must specify a component"));
        };
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let component_uid = get_package_uid_zero_flags(&computer, &self.metadata, Some(package), user)?;
        if caller % PER_USER_RANGE as i32 != component_uid % PER_USER_RANGE as i32 {
            return Err(security(format!("The calling UID ({caller}) does not match the target UID")));
        }
        let config = computer.state.framework_package_config.as_ref()
            .ok_or_else(|| illegal_state("Package has no Framework configuration"))?.live_resources();
        let allowed_package = config.override_component_ui_package();
        if allowed_package.is_empty() {
            return Err(security("There is no package defined as allowed to change a component's label or icon"));
        }
        const MATCH_SYSTEM_ONLY: i64 = 0x0010_0000;
        let allowed_uid = get_package_uid_flags(&computer, &self.metadata, Some(allowed_package),
            user, MATCH_SYSTEM_ONLY)?;
        if allowed_uid == -1 || caller % PER_USER_RANGE as i32 != allowed_uid % PER_USER_RANGE as i32 {
            return Err(security(format!("The calling UID ({caller}) is not allowed to change a component's label or icon")));
        }
        let component = format!("ComponentInfo{{{package}/{class}}}");
        let setting = computer.state.settings.package(package)
            .filter(|setting| setting.is_system() || setting.is_updated_system_app());
        let manifest = computer.state.manifests.as_ref().and_then(|manifests| manifests.package(package));
        let (Some(setting), Some(manifest)) = (setting, manifest) else {
            return Err(security(format!("Changing the label is not allowed for {component}")));
        };
        if !manifest.components.iter().any(|entry| entry.class_name == class) {
            return Err(illegal_argument(format!("Component {component} not found")));
        }

        self.authority.mutation_lock.with_lock(|| -> binder::Result<()> {
            {
                let mut live = self.authority.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                if live.settings.package(package).is_none_or(|current| current.app_id() != setting.app_id()) {
                    return Ok(());
                }
                let Some(registry) = live.user_states.registry_mut(user as u32) else { return Ok(()); };
                if !registry.set_component_presentation(package, class, label, icon) { return Ok(()); }
                live.generation = live.generation.wrapping_add(1);
                live.on_computer_state_changed();
            }
            self.enabled_settings.component_presentation_changed(package, class, user)
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
        })
    }

    fn app_provider_info(
        &self,
        authority: Option<&str>,
        component: Option<(&str, &str)>,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Option<NativeProviderComponent>> {
        // IPackageManagerBase selects snapshot() before calling Computer or reading the caller.
        // Retain that generation across live User/Context calls; no Package lock is held there.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let caller = Self::transaction_caller_uid()?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(None);
        }
        // Computer.updateFlagsForComponent delegates to updateFlags, not updateFlagsForResolve:
        // flags=0 is legal, safe mode adds nothing, and explicit direct-boot bits are untouched.
        let mut flags = flags as u32;
        if flags & 0x000c_0000 == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= if unlocked { 0x000c_0000 } else { 0x0008_0000 };
        }
        if component.is_some() {
            // getProviderInfo enforces cross-user permission before looking up the component;
            // resolveContentProvider instead needs its raw nullable ProviderInfo first.
            Self::enforce_provider_user_permission(&sources, caller, user, "get provider info")?;
        }
        let query = PackageSnapshotAuthority::query_app_provider_info(
                &computer.state, authority, component, flags, user,
            )
            .map_err(illegal_state)?;
        if component.is_none() {
            if query.is_some() && caller / PER_USER_RANGE as i32 != user_id {
                // AOSP checks UGM authority grants BEFORE enabled/visibility filtering, even
                // for root/system. No checkAuthorityGrants Native owner edge exists yet.
                // Do not replace that call by system bypass, an empty grant table or null.
                return Err(illegal_state("Cross-user resolveContentProvider requires the original UriGrantsManagerInternal.checkAuthorityGrants ProviderInfo path"));
            }
            if authority == Some("media") {
                // Original ContentProvider.isAuthorityRedirectedForCloneProfile queries UserInfo
                // even when no provider was found. Clone routing is outside this Settings input.
                return Err(illegal_state("Media resolveContentProvider requires the original clone-profile UserInfo routing path"));
            }
            Self::enforce_provider_user_permission(&sources, caller, user, "resolveContentProvider")?;
        }
        let info = query.map(|query| query.finish(caller))
            .transpose().map_err(illegal_state)?.flatten();
        let Some(info) = info else { return Ok(None); };
        self.app_provider_component_from_snapshot(&computer.state, info, user, caller).map(Some)
    }

    fn app_provider_component_from_snapshot(&self, snapshot: &PackageSnapshot,
        info: super::activity_manager_consumer::AppProviderInfo, user: u32, caller: i32)
        -> binder::Result<NativeProviderComponent> {
        let application_resources = self.application_resources_from_snapshot(
            snapshot, &info.package_name, user, caller)?;
        Ok(NativeProviderComponent {
            packageName: info.package_name,
            className: info.class_name,
            authority: info.authority,
            enabled: info.enabled,
            forceUriPermissions: info.force_uri_permissions,
            applicationResources: application_resources,
            metadata: service_queries::service_metadata(info.metadata.iter()).collect(),
        })
    }

    pub(super) fn enforce_provider_user_permission(
        sources: &PackageMetadataQuerySources,
        caller: i32,
        user: u32,
        operation: &str,
    ) -> binder::Result<()> {
        // Computer.hasCrossUserPermission(requireFull=false, checkShell=false). Preserve the
        // two original Context checks and their actual Binder errors, not a blanket gate.
        if caller as u32 / PER_USER_RANGE != user
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS",
            )? != 0
        {
            let message = format!("{operation}: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user}.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
            return Err(security(message));
        }
        Ok(())
    }

    fn caller(snapshot: &PackageSnapshot, calling_uid: i32) -> binder::Result<CoreQueryCaller> {
        snapshot.core_query_caller(calling_uid).map_err(|error| {
            illegal_state(format!(
                "Package caller visibility authority is unavailable: {error}"
            ))
        })
    }

    fn identity_if_visible(
        snapshot: &PackageSnapshot,
        package_name: &str,
        user_id: u32,
        caller: &CoreQueryCaller,
        cross_user_trusted: bool,
    ) -> binder::Result<Option<NativePackageIdentity>> {
        let visible = if cross_user_trusted {
            snapshot.has_active_package(package_name)
                && snapshot
                    .user_states
                    .state(user_id, package_name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
        } else {
            snapshot
                .application_visible(package_name, caller)
                .map_err(|error| {
                    illegal_state(format!(
                        "Package visibility query failed for {package_name:?}: {error}"
                    ))
                })?
        };
        if !visible {
            return Ok(None);
        }

        let record = snapshot.packages.package(package_name).ok_or_else(|| {
            illegal_state(format!(
                "visible package {package_name:?} has no packages.list identity"
            ))
        })?;
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            illegal_state(format!(
                "visible package {package_name:?} has no Package setting"
            ))
        })?;
        if record.app_id() != setting.app_id() {
            return Err(illegal_state(format!(
                "package {package_name:?} appId disagrees between packages.list ({}) and settings ({})",
                record.app_id(),
                setting.app_id()
            )));
        }
        let state = snapshot
            .user_states
            .state(user_id, package_name)
            .ok_or_else(|| {
                illegal_state(format!(
                    "visible package {package_name:?} has no state for user {user_id}"
                ))
            })?;
        let uid = user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .and_then(|uid| i32::try_from(uid).ok())
            .ok_or_else(|| {
                illegal_state(format!(
                    "package {package_name:?} UID overflows for user {user_id}"
                ))
            })?;
        let target_sdk_version = record.target_sdk_version().ok_or_else(|| {
            illegal_state(format!(
                "package {package_name:?} has no reconciled target SDK in packages.list"
            ))
        })?;
        if setting.code_path().is_empty() {
            return Err(illegal_state(format!(
                "package {package_name:?} has an empty reconciled code path"
            )));
        }

        Ok(Some(NativePackageIdentity {
            r#packageName: package_name.to_owned(),
            uid,
            r#versionCode: setting.version_code(),
            r#targetSdkVersion: target_sdk_version,
            r#codePath: setting.code_path().to_owned(),
            r#sharedUid: setting.has_shared_user(),
            r#systemPackage: setting.is_system(),
            r#updatedSystemPackage: setting.is_updated_system_app(),
            r#debuggable: record.debuggable,
            r#profileable: record.profileable,
            r#profileableFromShell: record.profileable_from_shell,
            r#installed: state.installed,
            r#instantApp: state.instant_app,
            r#suspended: state.suspended,
            r#virtualPreload: state.virtual_preload,
            r#firstInstallTimeMillis: state.first_install_time_millis,
        }))
    }

    fn encode_signers(signers: &[CertificateBytes]) -> binder::Result<Vec<u8>> {
        let mut output = Vec::new();
        for signer in signers {
            let length = u32::try_from(signer.len())
                .map_err(|_| illegal_state("Package signing certificate exceeds u32 length"))?;
            output.extend_from_slice(&length.to_le_bytes());
            output.extend_from_slice(signer);
        }
        Ok(output)
    }

    fn statsd_package_info(
        snapshot: &PackageSnapshot,
        package_name: &str,
        user_id: u32,
        uid_override: Option<i32>,
        apex: bool,
    ) -> binder::Result<Option<NativeStatsdPackageInfo>> {
        let setting = match snapshot.settings.package(package_name) {
            Some(setting) => setting,
            None => return Ok(None),
        };
        let manifest = if apex {
            snapshot
                .active_apex_manifests
                .as_ref()
                .and_then(|manifests| manifests.package(package_name))
        } else {
            snapshot
                .manifests
                .as_ref()
                .and_then(|manifests| manifests.package(package_name))
        };
        let Some(manifest) = manifest else { return Ok(None); };
        let uid = match uid_override {
            Some(uid) => uid,
            None => user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(setting.app_id()))
                .and_then(|uid| i32::try_from(uid).ok())
                .ok_or_else(|| {
                    illegal_state(format!(
                        "package {package_name:?} UID overflows for user {user_id}"
                    ))
                })?,
        };
        let initiating = setting.initiating_package();
        let installer = if initiating.map_or(false, |name| name != "com.android.shell") {
            initiating
        } else {
            setting.installer_package()
        }
        .unwrap_or("");
        Ok(Some(NativeStatsdPackageInfo {
            // PackageInfo exposes the original manifest name for versioned static libraries;
            // Package Settings remains keyed by the synthesized internal name.
            r#packageName: manifest.manifest_package_name.clone(),
            uid,
            r#versionCode: setting.version_code(),
            r#versionName: manifest.version_name.clone(),
            r#installerPackageName: installer.to_owned(),
            r#signingCertificateBlob: Self::encode_signers(setting.current_signing_certificates())?,
        }))
    }

    fn enforce_statsd_package_user(
        sources: &PackageMetadataQuerySources,
        caller: i32,
        user_id: u32,
        operation: &str,
    ) -> binder::Result<bool> {
        if !sources.users.exists(user_id).map_err(illegal_state)? {
            return Ok(false);
        }
        let caller_user = u32::try_from(caller)
            .map_err(|_| illegal_state("Binder supplied a negative caller UID"))?
            / PER_USER_RANGE;
        if caller_user != user_id
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS",
            )? != 0
        {
            return Err(security(format!(
                "{operation}: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}."
            )));
        }
        Ok(true)
    }
}

impl Interface for NativePackageManagerService {}

impl INativePackageManager for NativePackageManagerService {
    fn r#isSafeMode(&self) -> binder::Result<bool> {
        Ok(self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed))
    }
    fn r#getAppStandbyBatteryStatsUid(&self, package: Option<&str>, user: i32)
        -> binder::Result<i32> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        get_package_uid_flags(&computer, &self.metadata, package, user, 0x0000_2000)
    }
    fn r#getWellbeingPackageName(&self) -> binder::Result<Option<String>> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        (sources.wellbeing_package)()
    }

    fn r#getAppStandbyHeadlessCandidates(&self) -> binder::Result<Vec<String>> {
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        if Self::caller(&snapshot, caller)?.is_instant_app() { return Ok(Vec::new()); }
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        if !sources.users.exists(0).map_err(illegal_state)? { return Ok(Vec::new()); }
        // The flags explicitly contain both direct-boot classes: updateFlags has no
        // implicit direct-boot branch and no extra unlocking query.
        Self::enforce_provider_user_permission(&sources, caller, 0, "get installed packages")?;
        snapshot.app_standby_headless_candidates(caller).map_err(illegal_state)
    }

    fn r#queryAppStandbySystemLauncherPackages(&self) -> binder::Result<Vec<String>> {
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        if !sources.users.exists(0).map_err(illegal_state)? { return Ok(Vec::new()); }
        Self::enforce_provider_user_permission(&sources, caller, 0, "query intent activities")?;
        snapshot.app_standby_system_launcher_packages(caller).map_err(illegal_state)
    }
    fn r#setPackageStoppedState(&self, package: &str, stopped: bool, user: i32)
        -> binder::Result<()> {
        super::activity_manager_consumer::set_package_stopped_state(
            &self.authority, &self.metadata, &self.package_handler, package, stopped, user)
            .map_err(|error| {
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    error.into_callback_failure())
            })
    }

    fn r#isPackageSuspendedForUser(&self, package: &str, user_id: i32) -> binder::Result<bool> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let caller = Self::transaction_caller_uid()?;
        if user_id < 0 { return Err(illegal_argument("userId must be non-negative")); }
        let sources = self.metadata.lock().map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0 {
            return Err(security(format!("isPackageSuspendedForUser for user {user_id}: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL")));
        }
        if computer.state.settings.package(package).is_none() {
            return Err(illegal_argument(format!("Unknown target package: {package}")));
        }
        let filtered = if matches!(caller, 0 | 1000 | 2000) {
            // Original filterUninstall's isSystemOrRootOrShell bypass; do not require an
            // unrelated AppsFilter snapshot for this trusted Package settings query.
            false
        } else {
            computer.state.visibility()?.filter_app_access(package, caller, user_id as u32, true)
                .map_err(|error| illegal_state(error.to_string()))?
        };
        if filtered {
            return Err(illegal_argument(format!("Unknown target package: {package}")));
        }
        Ok(computer.state.user_states.state(user_id as u32, package).unwrap_or_default().suspended)
    }
    fn r#getSplashScreenTheme(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<Vec<u16>>> {
        // PMS snapshots before capturing the caller and enforcing cross-user access.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let caller = Self::transaction_caller_uid()?;
        let user = u32::try_from(user_id)
            .map_err(|_| illegal_argument(format!("Invalid userId {user_id}")))?;
        // enforceCrossUserPermission(requireFull=false, checkShell=false): no
        // profile permission, user-existence query or identity clearing is added.
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000) {
            let sources = self.metadata.lock()
                .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
                .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
            if (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")? != 0 {
                let message = format!("getSplashScreenTheme: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "PackageManager", &message);
                return Err(security(message));
            }
        }
        // Same getPackageStateForInstalledAndFiltered predicate as the Property
        // reader, retaining its resolved key for the following user-state lookup.
        let name = computer.state.resolve_internal_package_name(package_name, None, caller)
            .map_err(illegal_state)?;
        if computer.state.settings.package(&name).is_none() { return Ok(None); }
        let filtered = computer.state.visibility()?.filter_app_access(&name, caller, user, true)
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        if filtered { return Ok(None); }
        Ok(computer.state.user_states.registry(user)
            .and_then(|state| state.splash_screen_theme(&name)))
    }

    fn r#getHarmfulAppWarning(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<String>> {
        // IPackageManagerBase.snapshot() precedes ComputerEngine's Binder caller capture.
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        let user = u32::try_from(user_id).map_err(|_|
            illegal_argument(format!("Invalid userId {user_id}")))?;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        // enforceCrossUserPermission(requireFull=true, checkShell=true) runs before the
        // SET_HARMFUL_APP_WARNINGS check and before checking whether the package exists.
        if caller == 2_000 && sources.users.has_user_restriction(user,
            "no_debugging_features").map_err(illegal_state)? {
            return Err(security(format!(
                "Shell does not have permission to access user {user_id}")));
        }
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1_000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL")? != 0 {
            return Err(security(format!("getHarmfulAppInfo: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL to access user {user_id}.")));
        }
        let calling_app_id = caller % PER_USER_RANGE as i32;
        if !matches!(calling_app_id, 0 | 1_000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.SET_HARMFUL_APP_WARNINGS")? != 0 {
            return Err(security("Caller must have the android.permission.SET_HARMFUL_APP_WARNINGS permission."));
        }
        if snapshot.settings.package(package_name).is_none() {
            return Err(illegal_argument(format!("Unknown package: {package_name}")));
        }
        snapshot.user_states.registry(user)
            .map(|state| state.harmful_app_warning(package_name).map_err(illegal_state))
            .unwrap_or(Ok(None))
    }
    fn getPackageInstaller(&self) -> binder::Result<Option<binder::SpIBinder>> {
        let uid = Self::transaction_caller_uid()?;
        // Original system/root shortcut precedes the Computer/instant-app lookup.
        if !matches!(uid, 0 | 1000) {
            let snapshot = self.snapshot()?;
            if Self::caller(&snapshot, uid)?.is_instant_app() {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager",
                    "Returning null PackageInstaller for InstantApps");
                return Ok(None);
            }
        }
        self.installer.binder().map(Some).map_err(illegal_state)
    }
    fn getInstallerPackageName(&self, package: &str) -> binder::Result<Option<String>> {
        // IPackageManagerBase evaluates snapshot() before getCallingUserId.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let user = BinderTransactionContext::capture().calling_uid() / PER_USER_RANGE;
        // Computer.getInstallerPackageName obtains its own original callingUid.
        let caller = Self::transaction_caller_uid()?;
        let snapshot = &computer.state;
        let setting = snapshot.settings.package(package);
        // getInstallSource returns InstallSource.EMPTY for an APEX, even when
        // Settings has no corresponding package. Its installer is truly null.
        if snapshot.active_apex_manifests.as_ref()
            .map_or(false, |apex| apex.package(package).is_some()) { return Ok(None); }
        let Some(setting) = setting else {
            return Err(illegal_argument(format!("Unknown package: {package}")));
        };
        if snapshot.visibility()?.filter_app_access(package, caller, user, true)
            .map_err(|error| illegal_state(error.to_string()))? {
            return Err(illegal_argument(format!("Unknown package: {package}")));
        }
        let mut installer = setting.installer_package().map(str::to_owned);
        if let Some(name) = installer.as_ref() {
            if snapshot.settings.package(name).is_none()
                || snapshot.visibility()?.filter_app_access(name, caller,
                    (caller as u32) / PER_USER_RANGE, true)
                    .map_err(|error| illegal_state(error.to_string()))? {
                installer = None;
            }
        }
        Ok(installer)
    }
    fn r#getApplicationBooleanProperty(&self, property_name: &str, package_name: &str,
        user_id: i32) -> binder::Result<i32> {
        #[cfg(not(target_os = "android"))]
        use crate::native_package_state::manifest::ManifestMetaDataValue;
        // IPackageManagerBase.getPropertyAsUser captures the caller before snapshot().
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let snapshot = &computer.state;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let user = u32::try_from(user_id)
            .map_err(|_| illegal_argument(format!("Invalid userId {user_id}")))?;
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS")? != 0 {
            let same_profile = {
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                sources.users.is_same_profile_group((caller / PER_USER_RANGE as i32) as u32,
                    user).map_err(illegal_state)?
            };
            let profile_granted = if same_profile {
                let calling_package = computer.package_for_uid_internal(caller)?
                    .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                        Some("Computer.getPackage(callingUid) returned null")))?;
                (sources.check_interact_across_profiles_preflight)(caller,
                    Some(&calling_package))? == 0
            } else { false };
            if !profile_granted {
                let profile = if same_profile {
                    " or android.permission.INTERACT_ACROSS_PROFILES"
                } else { "" };
                let message = format!("getPropertyAsUser: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS{profile} to access user {user_id}.");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
                return Err(security(message));
            }
        }
        let name = snapshot.resolve_internal_package_name(package_name, None, caller)
            .map_err(illegal_state)?;
        if snapshot.settings.package(&name).is_none()
            || snapshot.visibility()?.filter_app_access(&name, caller, user, true)
                .map_err(|error| illegal_state(error.to_string()))? {
            return Ok(-1);
        }
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let Some(manifest) = manifests.package(&name) else { return Ok(-1); };
        #[cfg(not(target_os = "android"))]
        let value = match manifest.application_properties.get(property_name) {
            None => -1,
            Some(ManifestMetaDataValue::Boolean(true)) => 1,
            Some(_) => 0,
        };
        #[cfg(target_os = "android")]
        let value = manifest.application_properties.get(property_name)
            .map_or(-1, |property| i32::from(property.0.boolean()));
        Ok(value)
    }
    fn r#resolveExplicitActivity(&self, package_name: &str, class_name: &str,
        flags: i64, user_id: i32) -> binder::Result<Option<String>> {
        self.query_activity_info(package_name,class_name,flags,user_id).map(|value|value.map(|activity|
            native_framework::native_intent::ComponentName::new(activity.packageName,activity.name).flatten_to_string()))
    }
    #[allow(clippy::too_many_arguments)] // Filter projection of one original Intent.
    fn r#resolveActivity(&self, action: Option<&str>, categories: &[String],
        data_uri: Option<&str>, resolved_type: Option<&str>, package_name: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, intent_flags: i32,
        flags: i64, user_id: i32) -> binder::Result<Option<String>> {
        self.query_resolve_activity_info(action,categories,data_uri,resolved_type,package_name,
            component_package,component_class,intent_flags,flags,user_id).map(|value|value.map(|activity|
                native_framework::native_intent::ComponentName::new(activity.packageName,activity.name).flatten_to_string()))
    }
    fn r#resolveActivityInfo(&self,action:Option<&str>,categories:&[String],data_uri:Option<&str>,resolved_type:Option<&str>,
        package_name:Option<&str>,component_package:Option<&str>,component_class:Option<&str>,intent_flags:i32,flags:i64,user:i32)
        ->binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeActivityInfo::NativeActivityInfo>>{
        self.query_resolve_activity_info(action,categories,data_uri,resolved_type,package_name,component_package,component_class,intent_flags,flags,user)
    }
    fn r#getActivityInfo(&self,package:&str,class:&str,flags:i64,user:i32)
        ->binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeActivityInfo::NativeActivityInfo>>{
        self.query_activity_info(package,class,flags,user)
    }
    fn r#getHomeActivities(&self)->binder::Result<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeHomeActivities::NativeHomeActivities>{
        self.query_home_activities()
    }

    fn r#queryIntentActivityOptions(&self, caller_package: Option<&str>, caller_class: Option<&str>,
        specifics: Option<&[Option<NativeActivityOptionIntent>]>, query: &NativeActivityOptionIntent,
        flags: i64, user: i32) -> binder::Result<NativeActivityOptionsSlice> {
        let rows = self.query_intent_activity_options(caller_package, caller_class, specifics, query, flags, user)?;
        native_framework::native_package_client::package_home::split_intent_activity_options(rows)
    }

    fn r#querySearchActivities(&self, action: &str, package: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, flags: i64, user: i32)
        -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeSearchActivity::NativeSearchActivity>> {
        self.search_activities(action, package, component_package, component_class, flags, user)
    }

    fn r#queryNetworkStackServices(&self, user: i32) -> binder::Result<Vec<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeNetworkStackServiceCandidate::NativeNetworkStackServiceCandidate>> {
        self.network_stack_services(user)
    }
    fn r#resolveAppContentProvider(
        &self,
        authority: Option<&str>,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Option<NativeProviderComponent>> {
        self.app_provider_info(authority, None, flags, user_id)
    }

    fn r#getAppProviderInfo(
        &self,
        package_name: &str,
        class_name: &str,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Option<NativeProviderComponent>> {
        self.app_provider_info(None, Some((package_name, class_name)), flags, user_id)
    }

    fn r#queryAppContentProviders(&self, process_name: Option<&str>, uid: i32, flags: i64,
        metadata_key: Option<&str>)
        -> binder::Result<Vec<NativeProviderComponent>> {
        // Original IPackageManagerBase selects Computer before reading Binder UID.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let caller = Self::transaction_caller_uid()?;
        let user = if process_name.is_some() { uid / PER_USER_RANGE as i32 }
            else { caller / PER_USER_RANGE as i32 } as u32;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        Self::enforce_provider_user_permission(&sources, caller, user, "queryContentProviders")?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        let mut flags = flags as u32;
        if flags & 0x000c_0000 == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= if unlocked { 0x000c_0000 } else { 0x0008_0000 };
        }
        PackageSnapshotAuthority::query_app_content_providers(&computer.state, process_name,
            uid, flags, user, caller, metadata_key).map_err(illegal_state)?.into_iter()
            .map(|info| self.app_provider_component_from_snapshot(&computer.state, info, user, caller))
            .collect()
    }

    fn r#getAppComponentEnabledSetting(
        &self,
        package_name: &str,
        class_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        let caller = Self::transaction_caller_uid()?;
        if user_id < 0 {
            return Err(illegal_argument(format!("Invalid userId {user_id}")));
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000) {
            return Err(illegal_state(
                "Cross-user APP component state query needs original Package permission path",
            ));
        }
        if !sources
            .users
            .exists(user_id as u32)
            .map_err(illegal_state)?
        {
            return Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DISABLED);
        }
        let snapshot = self.snapshot()?;
        if snapshot.settings.package(package_name).is_none()
            || snapshot
                .visibility()?
                .filter_app_access(package_name, caller, user_id as u32, true)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            return Err(illegal_argument(format!(
                "Unknown component: ComponentInfo{{{package_name}/{class_name}}}"
            )));
        }
        let Some(user) = snapshot.user_states.registry(user_id as u32) else {
            return Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DEFAULT);
        };
        if user
            .enabled_components(package_name)
            .iter()
            .any(|name| name == class_name)
        {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_ENABLED)
        } else if user
            .disabled_components(package_name)
            .iter()
            .any(|name| name == class_name)
        {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DISABLED)
        } else {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DEFAULT)
        }
    }

    fn getPackageUidForUser(
        &self,
        package_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        // PMS Binder selects snapshotComputer before entering ComputerEngine.getPackageUid.
        let computer = self
            .authority
            .computer_snapshots
            .unfiltered(&self.authority)
            .map_err(illegal_state)?;
        get_package_uid_zero_flags(&computer, &self.metadata, package_name, user_id)
    }
    fn r#getAttentionServicePackageName(&self) -> binder::Result<Option<String>> {
        self.configured_system_service_package(resource_ids::CONFIG_DEFAULTATTENTIONSERVICE)
    }

    fn r#getSystemCaptionsServicePackageName(&self) -> binder::Result<Option<String>> {
        self.configured_system_service_package(
            resource_ids::CONFIG_DEFAULTSYSTEMCAPTIONSMANAGERSERVICE,
        )
    }

    fn r#getApplicationEnabledSetting(&self, package: &str, user_id: i32)
        -> binder::Result<i32> {
        // IPackageManagerBase first selects Computer. Its user check precedes callingUid,
        // flags are not updated and no ApplicationInfo/cache/provider query is introduced.
        let snapshot = self.snapshot()?;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if user_id < 0 || !sources.users.exists(user_id as u32).map_err(illegal_state)? {
            return Ok(2);
        }
        let caller = Self::transaction_caller_uid()?;
        if caller / PER_USER_RANGE as i32 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS")? != 0 {
            return Err(security(format!("get enabled: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.")));
        }
        if snapshot.settings.package(package).is_none()
            || snapshot.visibility()?.filter_app_access(package, caller, user_id as u32, true)
                .map_err(|error| illegal_state(error.to_string()))? {
            return Err(illegal_argument(format!("Unknown package: {package}")));
        }
        Ok(snapshot.user_states.registry(user_id as u32)
            .map_or(0, |state| state.enabled_state(package)))
    }

    fn r#setApplicationEnabledSetting(&self, package: &str, new_state: i32, flags: i32,
        user_id: i32, calling_package: Option<&str>) -> binder::Result<()> {
        // PMS's wrapper checks UserManager before deriving the nullable caller attribution.
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if user_id < 0 || !sources.users.exists(user_id as u32).map_err(illegal_state)? {
            return Ok(());
        }
        let transaction = BinderTransactionContext::capture();
        let caller = i32::try_from(transaction.calling_uid())
            .map_err(|_| illegal_state("Binder caller UID exceeds Android's signed UID range"))?;
        let calling_package = calling_package.map(str::to_owned).unwrap_or_else(|| caller.to_string());
        // setEnabledSettings captures its pre-lock Computer before permission/validation.
        // Keep this generation alive without a Package RwLock across User/Context calls.
        let _pre_lock = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let caller_user = caller as u32 / PER_USER_RANGE;
        if caller == 2000 && sources.users
            .has_user_restriction(user_id as u32, "no_debugging_features").map_err(illegal_state)? {
            return Err(security(format!("Shell does not have permission to access user {user_id}")));
        }
        if caller_user != user_id as u32 && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS")? != 0 {
            let message = format!("set enabled: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "PackageManager", &message);
            return Err(security(message));
        }
        if !(0..=4).contains(&new_state) {
            return Err(illegal_argument(format!("Invalid new component state: {new_state}")));
        }
        let allowed_by_permission = (sources.check_calling_or_self_permission)(
            "android.permission.CHANGE_COMPONENT_ENABLED_STATE")? == 0;
        let retained = self.authority.mutation_lock.with_lock(|| -> binder::Result<_> {
            let snapshot = self.authority.computer_snapshots.unfiltered(&self.authority)
                .map_err(illegal_state)?;
            let state = &snapshot.state;
            let setting = state.settings.package(package);
            let visibility = state.visibility()?;
            // Computer.getPackagesForUid uses the original UID's user even after replacing
            // an SDK-sandbox appId. An instant caller cannot enumerate its shared UID.
            let calling_app = if super::is_sdk_sandbox_uid(caller) {
                state.uid_owners.base_sdk_sandbox_uid()
                    .map_err(|error| illegal_state(error.to_string()))? as u32 % PER_USER_RANGE
            } else { caller as u32 % PER_USER_RANGE };
            let instant = visibility.caller(caller)
                .map_err(|error| illegal_state(error.to_string()))?.is_instant_app();
            let is_caller_target = if let Some(setting) = setting {
                setting.app_id() == calling_app && !(setting.has_shared_user() && instant)
                    && state.user_states.state(caller_user, package).unwrap_or_default().installed
                    && !visibility.filter_app_access(package, caller, caller_user, false)
                        .map_err(|error| illegal_state(error.to_string()))?
            } else { false };
            if !is_caller_target && !allowed_by_permission {
                return Err(security(format!("Attempt to change component state; pid={}, uid={caller}, package={package}",
                    transaction.calling_pid())));
            }
            let setting = setting.ok_or_else(|| illegal_argument(format!("Unknown package: {package}")))?;
            if visibility.filter_app_access(package, caller, user_id as u32, true)
                .map_err(|error| illegal_state(error.to_string()))? {
                return Err(illegal_argument(format!("Unknown package: {package}")));
            }
            if !is_caller_target && self.protected_packages
                .is_package_state_protected(user_id, package).map_err(illegal_state)? {
                return Err(security(format!("Cannot disable a protected package: {package}")));
            }
            if caller == 2000 && setting.public_flags() & (1 << 8) == 0 {
                let old = state.user_states.registry(user_id as u32)
                    .map_or(0, |user| user.enabled_state(package));
                if !matches!(old, 0 | 1 | 3) || !matches!(new_state, 0 | 1 | 3) {
                    // ComponentEnabledSetting.getComponentName() is actually null here.
                    return Err(security(format!("Shell cannot change component state for null to {new_state}")));
                }
            }
            Ok(snapshot)
        })?;
        // Preserve the original separate second mLock acquisition and unchanged-state exit.
        let unchanged = self.authority.mutation_lock.with_lock(|| -> binder::Result<bool> {
            let state = self.snapshot()?;
            if state.settings.package(package).is_none() {
                return Err(illegal_state("Retained PackageSetting removal lifecycle is not paired"));
            }
            Ok(state.user_states.registry(user_id as u32)
                .map_or(0, |user| user.enabled_state(package)) == new_state)
        })?;
        if unchanged { return Ok(()); }
        // The retained Computer supplies the original checked package/manifest facts. Do not
        // mutate before system-stub handling and the installer/cache/broadcast effects are
        // paired. This is still a WIP receiver, not a completed application-setting API.
        let retained_setting = retained.state.settings.package(package)
            .expect("the validated Computer retains its PackageSetting");
        let manifests = retained.state.manifests.as_ref()
            .ok_or_else(|| illegal_state("Parsed Package authority is not paired"))?;
        // PackageSetting.getPkg() may actually be null. Only the captured original system
        // scan fact selects decompression; the setter never guesses it from the path today.
        let is_system_stub = manifests.package(package)
            .map_or(false, |parsed| parsed.is_stub) && retained_setting.is_system();
        if is_system_stub && matches!(new_state, 0 | 1) {
            return Err(illegal_state("InstallPackageHelper.enableCompressedPackage is not paired"));
        }
        self.enabled_settings.set_application(package, new_state, flags, user_id as u32,
            &calling_package, &sources, retained_setting.app_id())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn r#overrideLabelAndIcon(&self, package: Option<&str>, class: Option<&str>,
        label: Option<&[u16]>, icon: i32, user: i32) -> binder::Result<()> {
        let label = label.filter(|label| !label.is_empty())
            .ok_or_else(|| illegal_argument("Override label should be a valid String"))?;
        self.update_component_label_icon(package, class, Some(label.to_vec()), Some(icon), user)
    }

    fn r#restoreLabelAndIcon(&self, package: Option<&str>, class: Option<&str>, user: i32)
        -> binder::Result<()> {
        self.update_component_label_icon(package, class, None, None, user)
    }

    fn r#setComponentEnabledSetting(
        &self,
        package_name: &str,
        class_name: &str,
        new_state: i32,
        flags: i32,
        user_id: i32,
    ) -> binder::Result<()> {
        // PMS.setComponentEnabledSetting -> setEnabledSettings, single-component branch.
        // Retain the original transaction through all Context/User calls and both mLock regions.
        let transaction = BinderTransactionContext::capture();
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if user_id < 0
            || !sources
                .users
                .exists(user_id as u32)
                .map_err(illegal_state)?
        {
            return Ok(());
        }
        let caller = i32::try_from(transaction.calling_uid())
            .map_err(|_| illegal_state("Binder caller UID exceeds Android's signed UID range"))?;
        let caller_user = caller as u32 / PER_USER_RANGE;
        if caller == 2000
            && sources
                .users
                .has_user_restriction(user_id as u32, "no_debugging_features")
                .map_err(illegal_state)?
        {
            return Err(security(format!(
                "Shell does not have permission to access user {user_id}"
            )));
        }
        if caller_user != user_id as u32
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS",
            )? != 0
        {
            let message = format!("set enabled: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
            return Err(security(message));
        }
        if !(0..=4).contains(&new_state) {
            return Err(illegal_argument(format!(
                "Invalid new component state: {new_state}"
            )));
        }
        // Context permission calls precede mLock and never run under the snapshot RwLock.
        let allowed_by_permission = (sources.check_calling_or_self_permission)(
            "android.permission.CHANGE_COMPONENT_ENABLED_STATE",
        )? == 0;
        let component = format!("ComponentInfo{{{package_name}/{class_name}}}");
        let retained_app_id = self.authority.mutation_lock.with_lock(|| -> binder::Result<Option<u32>> {
            let snapshot = self.snapshot()?;
            let setting = snapshot.settings.package(package_name);
            let visibility = snapshot.visibility()?;
            let calling_app_id = if super::is_sdk_sandbox_uid(caller) {
                snapshot.uid_owners.base_sdk_sandbox_uid()
                    .map_err(|error| illegal_state(error.to_string()))? as u32 % PER_USER_RANGE
            } else { caller as u32 % PER_USER_RANGE };
            let instant_caller = visibility.caller(caller)
                .map_err(|error| illegal_state(error.to_string()))?.is_instant_app();
            // Membership in Computer.getPackagesForUid, from Settings rather than packages.list.
            let is_caller_target = if let Some(setting) = setting {
                setting.app_id() == calling_app_id && !(setting.has_shared_user() && instant_caller)
                    && snapshot.user_states.state(caller_user, package_name)
                        .map_or(true, |state| state.installed)
                    && !visibility.filter_app_access(package_name, caller, caller_user, false)
                        .map_err(|error| illegal_state(error.to_string()))?
            } else { false };
            if !is_caller_target && !allowed_by_permission {
                return Err(security(format!("Attempt to change component state; pid={}, uid={caller}, component={component}",
                    transaction.calling_pid())));
            }
            let setting = setting.ok_or_else(|| illegal_argument(format!("Unknown component: {component}")))?;
            if visibility.filter_app_access(package_name, caller, user_id as u32, true)
                .map_err(|error| illegal_state(error.to_string()))? {
                return Err(illegal_argument(format!("Unknown component: {component}")));
            }
            if !is_caller_target && self.protected_packages.is_package_state_protected(user_id, package_name)
                .map_err(illegal_state)? {
                return Err(security(format!("Cannot disable a protected package: {package_name}")));
            }
            if caller == 2000 && setting.public_flags() & (1 << 8) == 0 {
                return Err(security(format!("Shell cannot change component state for {component} to {new_state}")));
            }
            if !allowed_by_permission && class_name == "android.app.AppDetailsActivity" {
                return Err(security("Cannot disable a system-generated component"));
            }
            let manifest = snapshot.manifests.as_ref().and_then(|manifests| manifests.package(package_name));
            if !manifest.map_or(false, |manifest| {
                manifest.components.iter().any(|component| component.class_name == class_name)
                    || manifest.instrumentation_components.contains_key(class_name)
                    || manifest.backup_agent_name.as_deref() == Some(class_name)
            }) {
                if manifest.map_or(false, |manifest| manifest.target_sdk_version >= 16) {
                    return Err(illegal_argument(format!("Component class {class_name} does not exist in {package_name}")));
                }
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager",
                    &format!("Failed setComponentEnabledSetting: component class {class_name} does not exist in {package_name}"));
                return Ok(None);
            }
            Ok(Some(setting.app_id()))
        })?;
        // Do not merge the original validation and update monitor acquisitions.
        let Some(retained_app_id) = retained_app_id else { return Ok(()); };
        self.enabled_settings.set_component(package_name, class_name, new_state, flags,
            user_id as u32, &sources, retained_app_id)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn r#getSystemComponentEnabledSetting(
        &self,
        package_name: &str,
        class_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        // This private Native projection is only the existing AMS/AppGlobals consumer. Do not
        // use it as evidence for arbitrary caller/instant-app component-query visibility.
        let caller = BinderTransactionContext::capture();
        if !matches!(caller.calling_uid(), 0 | 1000) {
            return Err(security(
                "system component-state query requires system or root",
            ));
        }
        // ComputerEngine.getComponentEnabledSetting enforces the user before querying state;
        // unlike the application-level getter, a negative user is not a disabled result.
        if user_id < 0 {
            return Err(illegal_argument(format!("Invalid userId {user_id}")));
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources
            .users
            .exists(user_id as u32)
            .map_err(illegal_state)?
        {
            return Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DISABLED);
        }
        let snapshot = self.snapshot()?;
        if snapshot.settings.package(package_name).is_none() {
            return Err(illegal_argument(format!(
                "Unknown component: ComponentInfo{{{package_name}/{class_name}}}"
            )));
        }
        // Settings.getComponentEnabledSettingLPr checks the package, not manifest class presence.
        // System/root are not filtered by ComputerEngine.shouldFilterApplication.
        let Some(user) = snapshot.user_states.registry(user_id as u32) else {
            return Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DEFAULT);
        };
        if user
            .enabled_components(package_name)
            .iter()
            .any(|name| name == class_name)
        {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_ENABLED)
        } else if user
            .disabled_components(package_name)
            .iter()
            .any(|name| name == class_name)
        {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DISABLED)
        } else {
            Ok(crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DEFAULT)
        }
    }

    fn r#getBinderCallsStatsTrustedPackages(
        &self,
    ) -> binder::Result<Vec<NativeBinderCallsStatsPackage>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "BinderCallsStats package trustlist requires system or root",
            ));
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;

        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        // Both direct-boot match bits in the Java query make updateFlagsForPackage independent
        // of UserManager's unlocking state. Capture PackageInfo.packageName and uid in Package's
        // ArrayMap order, then drop the Package snapshot before calling the Permission owner.
        let packages = {
            let snapshot = self.snapshot()?;
            let manifests = snapshot
                .manifests
                .as_ref()
                .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
            let mut packages = Vec::new();
            for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
                if !snapshot
                    .user_states
                    .is_available_for_installed_query(0, package_name)
                {
                    continue;
                }
                let Some(manifest) = manifests.package(package_name) else {
                    continue;
                };
                let uid = i32::try_from(setting.app_id()).map_err(|_| {
                    illegal_state(format!(
                        "package {package_name:?} UID exceeds Android's signed range"
                    ))
                })?;
                packages.push((
                    package_name.to_owned(),
                    manifest.manifest_package_name.clone(),
                    uid,
                ));
            }
            packages
        };
        let mut trusted = Vec::new();
        for (internal_name, external_name, uid) in packages {
            if sources.permissions.check_package_permission(
                Some(&internal_name),
                Some("android.permission.UPDATE_DEVICE_STATS"),
                0,
            )? == 0
            {
                trusted.push(NativeBinderCallsStatsPackage {
                    r#packageName: external_name,
                    uid,
                });
            }
        }
        Ok(trusted)
    }

    fn r#getStatsdUidMapPackages(
        &self,
        user_ids: &[i32],
    ) -> binder::Result<Vec<NativeStatsdPackageInfo>> {
        let caller = Self::transaction_caller_uid()?;
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        let snapshot = self.snapshot()?;
        if Self::caller(&snapshot, caller)?.is_instant_app() {
            return Ok(Vec::new());
        }
        let mut output = Vec::new();
        for &raw_user_id in user_ids {
            let Ok(user_id) = u32::try_from(raw_user_id) else { continue; };
            if !Self::enforce_statsd_package_user(
                &sources,
                caller,
                user_id,
                "get installed packages",
            )? {
                continue;
            }
            for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
                if let Some(info) =
                    Self::statsd_package_info(&snapshot, package_name, user_id, None, false)?
                {
                    output.push(info);
                }
            }
            // StatsCompanion appends the active APEX query for each requested UserHandle. That
            // query itself is made through the system Context, so its ApplicationInfo UID is in
            // user zero even when the enclosing APK query targets another user. The source query
            // walks the same Package ArrayMap as the APK query and filters for active APEXes.
            if let Some(apexes) = snapshot.active_apex_manifests.as_ref() {
                for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
                    if apexes.package(package_name).is_none() {
                        continue;
                    }
                    if let Some(info) =
                        Self::statsd_package_info(&snapshot, package_name, 0, None, true)?
                    {
                        output.push(info);
                    }
                }
            }
        }
        Ok(output)
    }

    fn r#getStatsdPackageInfo(
        &self,
        package_name: &str,
        uid: i32,
    ) -> binder::Result<Option<NativeStatsdPackageInfo>> {
        if package_name.is_empty() {
            return Err(illegal_argument("packageName must be non-empty"));
        }
        let target_uid = u32::try_from(uid)
            .map_err(|_| illegal_argument("uid must be a non-negative Android UID"))?;
        let user_id = target_uid / PER_USER_RANGE;
        let caller = Self::transaction_caller_uid()?;
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !Self::enforce_statsd_package_user(&sources, caller, user_id, "get package info")? {
            return Ok(None);
        }
        let snapshot = self.snapshot()?;
        let internal_name = snapshot
            .resolve_internal_package_name(package_name, None, caller)
            .map_err(illegal_state)?;
        let query_caller = Self::caller(&snapshot, caller)?;
        if !matches!(caller, 0 | 1000)
            && !snapshot
                .application_visible(&internal_name, &query_caller)
                .map_err(|error| {
                    illegal_state(format!(
                        "Package visibility query failed for {package_name:?}: {error}"
                    ))
                })?
        {
            return Ok(None);
        }
        Self::statsd_package_info(&snapshot, &internal_name, user_id, Some(uid), false)
    }

    fn r#getSystemServiceApplicationInfo(
        &self,
        package: &[u16],
        user: i32,
    ) -> binder::Result<Option<service_queries::NativeServiceApplicationInfo>> {
        self.system_service_application_info(package, user)
    }
    fn r#resolveAppOpsActivityRecognizerService(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<NativeAppOpsActivityRecognizerService>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "AppOpsPolicy service resolution requires system or root",
            ));
        }
        self.authority
            .appops_resolve_activity_recognizer_service(package_name)
            .map(|service| {
                service.map(|service| NativeAppOpsActivityRecognizerService {
                    appId: service.app_id as i32,
                    packageName: service.package_name,
                    allowListedTagsMetadata: service.allow_listed_tags_metadata,
                })
            })
            .map_err(illegal_state)
    }
    fn r#querySystemServiceComponents(
        &self,
        action: &str,
        package: Option<&[u16]>,
        user: i32,
    ) -> binder::Result<Vec<service_queries::NativeServiceComponent>> {
        self.system_service_components(Some(action), package, None, user, true, 0)
    }

    fn r#querySystemServiceComponentsWithExtraFlags(
        &self,
        action: &str,
        package: Option<&[u16]>,
        user: i32,
        extra_flags: i32,
    ) -> binder::Result<Vec<service_queries::NativeServiceComponent>> {
        self.system_service_components(Some(action), package, None, user, true, extra_flags)
    }

    fn r#querySyncAdapterServices(&self, user: i32, allow_instant: bool)
        -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeSyncAdapterService::NativeSyncAdapterService>> {
        self.sync_adapter_services(user, allow_instant)
    }

    #[allow(clippy::too_many_arguments)] // One original Intent's Binder filter projection.
    fn r#queryIntentServices(&self, action: Option<&str>, categories: &[String],
        data_uri: Option<&str>, resolved_type: Option<&str>, package_name: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, intent_flags: i32,
        flags: i64, user_id: i32) -> binder::Result<Vec<
            native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
                NativeServiceResolveInfo::NativeServiceResolveInfo>> {
        // IPackageManagerBase captures the actual caller before snapshot(), not from a
        // client field. Hold this Computer through resolution and every result projection.
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let component = match (component_package, component_class) {
            (None, None) => None,
            (Some(package), Some(class)) => Some(
                native_framework::native_intent::ComponentName::new(package, class)),
            _ => return Err(service_queries::service_query_unpaired(
                "incomplete component identity")),
        };
        let mut intent = native_framework::native_intent::Intent {
            action: action.map(str::to_owned), package_name: package_name.map(str::to_owned),
            component, flags: intent_flags as u32,
            ..native_framework::native_intent::Intent::default()
        };
        intent.set_data_and_mime_type(data_uri.map(str::to_owned), resolved_type.map(str::to_owned));
        for category in categories { intent.categories.insert(category.clone()); }
        self.query_intent_services_on_computer(&computer, intent, flags, user_id, caller)
    }

    fn r#queryReceiverPackageNames(&self, action: Option<&str>, intent_flags: i32,
        flags: i64, user_id: i32) -> binder::Result<Vec<String>> {
        use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY};
        use crate::native_package_state::manifest::ComponentKind;
        // IPackageManagerBase captures snapshot() before ResolveIntentHelper's
        // live User query; no Package state lock crosses either external call.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let sources = self.metadata.lock().map_err(|_|
            illegal_state("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        let caller = Self::transaction_caller_uid()?;
        Self::enforce_provider_user_permission(&sources, caller, user, "query intent receivers")?;
        let snapshot = &computer.state;
        if Self::caller(snapshot, caller)?.is_instant_app() {
            return Err(resolve_activity_unpaired("instant caller receiver visibility"));
        }
        let mut flags = u32::try_from(flags)
            .map_err(|_| resolve_activity_unpaired("high receiver flag bits"))?;
        // Partner requests MATCH_SYSTEM_ONLY, without metadata, selectors,
        // explicit components or MIME/data. Do not fabricate other API paths.
        let admitted = MATCH_SYSTEM_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
            | 0x1000_0000; // MATCH_DIRECT_BOOT_AUTO, original implicit warning flag.
        if flags & MATCH_SYSTEM_ONLY == 0 || flags & !admitted != 0 {
            return Err(resolve_activity_unpaired("other receiver generation flags"));
        }
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        let intent = native_framework::native_intent::Intent {
            action: action.map(str::to_owned), flags: intent_flags as u32,
            ..native_framework::native_intent::Intent::default()
        };
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps = snapshot.apps_filter.as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        // Existing resolver keeps enabled/install/direct-boot, instant-target
        // exclusion and the same normal caller's AppsFilter result and order.
        // applyPostResolutionFilter has allowDynamicSplits=false here; no
        // installer Activity or receiver resource loading belongs to this read.
        Ok(ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps)
            .query(&ComponentQuery { intent: intent.query(), kind: ComponentKind::Receiver,
                flags, user_id: user, calling_uid: caller })
            .into_iter().map(|row| row.package_name).collect())
    }

    fn r#queryWidgetReceivers(&self, package: Option<&str>, component_package: Option<&str>,
        component_class: Option<&str>, flags: i64, user_id: i32) -> binder::Result<Vec<
            widget_receiver_queries::NativeReceiverResolveInfo>> {
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let component = match (component_package, component_class) {
            (None, None) => None,
            (Some(package), Some(class)) => Some(
                native_framework::native_intent::ComponentName::new(package, class)),
            _ => return Err(widget_receiver_queries::unpaired("incomplete component identity")),
        };
        self.widget_receivers_on_computer(&computer, package, component, flags, user_id, caller, false)
    }

    fn r#getReceiverInfo(&self, package: &str, class: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<widget_receiver_queries::NativeReceiverResolveInfo>> {
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        self.widget_receivers_on_computer(&computer, None,
            Some(native_framework::native_intent::ComponentName::new(package, class)),
            flags, user_id, caller, true).map(|mut rows| rows.pop())
    }

    fn r#isInstantPackage(&self, package: &str, user_id: i32) -> binder::Result<bool> {
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(illegal_state)?;
        if user_id < 0 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some(format!("Invalid userId {user_id}"))));
        }
        if caller / 100_000 != user_id && !matches!(caller, 0 | 1000) {
            let sources = self.metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
                .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
            // isInstantApp requires FULL, unlike receiver resolution.
            if (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0 {
                let message = format!("isInstantApp: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL to access user {user_id}.");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "PackageManager", &message);
                return Err(security(message));
            }
        }
        // No invented User.exists check: original getUserStateOrDefault applies to
        // an absent user as well. The live instant/access facts stay in Package.
        computer.state.visibility()?.instant_package_visible_to_caller(package, caller, user_id as u32)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#getCanonicalPackageNames(&self, names: &[String]) -> binder::Result<Vec<String>> {
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(illegal_state)?;
        computer.state.visibility()?.canonical_package_names(names, caller)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn querySystemKeyboardLayoutReceivers(
        &self,
    ) -> binder::Result<Vec<NativeKeyboardLayoutReceiver>> {
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
        };
        use crate::native_package_state::manifest::{ComponentKind, ManifestMetaDataValue};

        // KeyboardLayoutManager visits this fixed implicit query through its system Context.
        // This narrow Binder surface is not an arbitrary application's receiver-query API.
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "Input keyboard-layout receiver query requires system or root",
            ));
        }
        let computer = self
            .authority
            .computer_snapshots
            .unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let snapshot = &computer.state;
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter authority is unavailable"))?;
        let mut flags = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        if self
            .authority
            .safe_mode
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let intent = native_framework::native_intent::Intent::with_action(
            "android.hardware.input.action.QUERY_KEYBOARD_LAYOUTS",
        );
        let results = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: intent.query(),
            kind: ComponentKind::Receiver,
            flags,
            user_id: 0,
            calling_uid: caller,
        });
        let user_state = snapshot
            .user_states
            .registry(0)
            .ok_or_else(|| illegal_state("Existing User has no Package state"))?;
        results
            .into_iter()
            .filter(|resolved| {
                !snapshot
                    .visibility_state
                    .is_hidden_until_installed(&resolved.package_name)
                    || user_state.state(&resolved.package_name).installed
            })
            .map(|resolved| {
                let manifest = manifests.package(&resolved.package_name).ok_or_else(|| {
                    illegal_state("Resolved keyboard receiver lost package manifest")
                })?;
                let component = manifest
                    .components
                    .iter()
                    .find(|component| {
                        component.kind == ComponentKind::Receiver
                            && component.class_name == resolved.class_name
                    })
                    .ok_or_else(|| {
                        illegal_state("Resolved keyboard receiver lost manifest component")
                    })?;
                // Bundle.getInt(key) returns zero for absent or non-int metadata; a resource
                // reference is stored as an int by ParsedComponentUtils.addMetaData.
                let keyboard_layouts_resource_id = match component
                    .meta_data
                    .get("android.hardware.input.metadata.KEYBOARD_LAYOUTS")
                {
                    Some(ManifestMetaDataValue::Resource(id)) => *id as i32,
                    Some(ManifestMetaDataValue::Integer(value)) => *value,
                    _ => 0,
                };
                // ResolveInfo.activityInfo.applicationInfo already carries the selected code,
                // split and overlay resource paths. getResourcesForApplication later consumes this
                // same value; it must not issue a fresh Package snapshot query at XML-load time.
                let setting = snapshot
                    .settings
                    .package(&resolved.package_name)
                    .ok_or_else(|| {
                        illegal_state("Resolved keyboard receiver lost PackageSetting")
                    })?;
                let paths = super::activity_manager_consumer::loaded_package_facts(
                    &resolved.package_name,
                    manifest,
                    setting.has_shared_user(),
                    setting.volume_uuid(),
                    0,
                )
                .map_err(illegal_state)?;
                let query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
                    &resolved.package_name,
                    0,
                    caller,
                    Some(snapshot.generation),
                )
                .map_err(illegal_state)?;
                let assets =
                    super::resource_assets_consumer::resource_assets_for_resolved_application(
                        snapshot,
                        &self.authority,
                        &query,
                    )
                    .map_err(illegal_state)?;
                let base_configuration_splits =
                    if assets.isolated_split_loading() && !assets.splits().is_empty() {
                        Some(
                            assets
                                .split_dependencies()
                                .iter()
                                .find(|node| node.asset_index() == 0)
                                .ok_or_else(|| {
                                    illegal_state("Keyboard receiver lacks base split dependency")
                                })?
                                .configuration_asset_indices()
                                .iter()
                                .map(|index| {
                                    i32::try_from(*index).map_err(|_| {
                                        illegal_state("Keyboard receiver split index overflow")
                                    })
                                })
                                .collect::<binder::Result<Vec<_>>>()?,
                        )
                    } else {
                        None
                    };
                let application_resources = NativeApplicationResources {
                    packageName: resolved.package_name.clone(),
                    uid: assets.uid() as i32,
                    targetSdkVersion: manifest.target_sdk_version,
                    requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
                    compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
                    largestWidthLimitDp: manifest.largest_width_limit_dp,
                    packageGeneration: snapshot.generation as i64,
                    debuggable: manifest.debuggable,
                    dataDir: Some(paths.data_dir),
                    credentialProtectedDataDir: paths.credential_protected_data_dir,
                    deviceProtectedDataDir: paths.device_protected_data_dir,
                    defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
                    baseResourcePath: assets.base_resource_path().to_owned(),
                    splitResourcePaths: assets
                        .splits()
                        .iter()
                        .map(|split| split.resource_path().to_owned())
                        .collect(),
                    sharedLibraryFiles: assets.shared_library_resource_paths().to_vec(),
                    overlayPaths: assets
                        .overlay_paths()
                        .map(|paths| paths.overlay_paths().iter().cloned().map(Some).collect()),
                    baseConfigurationSplits: base_configuration_splits,
                };
                Ok(NativeKeyboardLayoutReceiver {
                    packageName: resolved.package_name,
                    className: resolved.class_name,
                    priority: resolved.priority,
                    systemApp: resolved.system,
                    hasMetaData: !component.meta_data.is_empty(),
                    keyboardLayoutsResourceId: keyboard_layouts_resource_id,
                    labelResourceId: component.label_resource_id as i32,
                    nonLocalizedLabel: component.non_localized_label.clone(),
                    applicationResources: application_resources,
                })
            })
            .collect()
    }

    fn r#getSystemServiceComponent(
        &self,
        package: &[u16],
        class_name: &[u16],
        user: i32,
    ) -> binder::Result<Option<service_queries::NativeServiceComponent>> {
        self.system_service_components(None, None, Some((package, class_name)), user, true, 0)
            .map(|results| results.into_iter().next())
    }
    fn r#queryAppBindingServiceComponents(
        &self,
        action: &str,
        package: &[u16],
        user: i32,
    ) -> binder::Result<Vec<service_queries::NativeServiceComponent>> {
        self.system_service_components(Some(action), Some(package), None, user, false, 0)
    }

    fn getSdkSandboxPackageName(&self) -> binder::Result<Option<String>> {
        self.authority
            .appops_sdk_sandbox_package_name()
            .map_err(illegal_state)
    }

    fn getServicesSystemSharedLibraryPackageName(&self) -> binder::Result<Option<String>> {
        self.snapshot()?
            .services_extension_package
            .clone()
            .map(Some)
            .ok_or_else(|| illegal_state("PMS services extension package was not resolved at boot"))
    }

    fn r#getPermissionControllerPackageName(&self) -> binder::Result<String> {
        let caller = binder::ThreadState::get_calling_uid();
        let user = caller / PER_USER_RANGE;
        let computer = self
            .authority
            .computer_snapshots
            .unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let snapshot = &computer.state;
        let name = snapshot
            .required_permission_controller_package
            .as_deref()
            .ok_or_else(|| illegal_state("PermissionController is not found"))?;
        let internal_name = snapshot
            .resolve_internal_package_name(name, None, caller as i32)
            .map_err(illegal_state)?;
        if snapshot.settings.package(&internal_name).is_none()
            || snapshot
                .visibility()?
                .filter_app_access(&internal_name, caller as i32, user, true)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            return Err(illegal_state("PermissionController is not found"));
        }
        Ok(name.to_owned())
    }
    fn r#getDefaultPermissionProviderPackage(
        &self,
        authority: &str,
        user_id: i32,
    ) -> binder::Result<Option<String>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "Default permission policy input requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(None);
        }
        // Both direct-boot bits are explicit. The real caller is system/root (user zero),
        // never a clone profile; ordinary cross-user enforcement returns for these UIDs.
        // A raw non-null cross-user ProviderInfo still needs URI grants BEFORE that check.
        self.authority
            .default_permission_provider_package(authority, user, caller)
    }

    fn r#resolveDefaultPermissionActivity(
        &self,
        action: &str,
        categories: &[String],
        data_uri: Option<&str>,
        mime_type: Option<&str>,
        package_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<Option<String>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "Default permission policy input requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(None);
        }
        let mut intent = native_framework::native_intent::Intent::with_action(action);
        for category in categories {
            intent.add_category(category.clone());
        }
        intent.set_data_and_mime_type(data_uri.map(str::to_owned), mime_type.map(str::to_owned));
        intent.package_name = package_name.map(str::to_owned);
        let snapshot = self.snapshot()?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter authority is unavailable"))?;
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE,
            MATCH_SYSTEM_ONLY, MATCH_UNINSTALLED_PACKAGES,
        };
        let mut flags =
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_UNINSTALLED_PACKAGES;
        let user_state = snapshot
            .user_states
            .registry(user)
            .ok_or_else(|| illegal_state("Existing User has no Package state"))?;
        if self
            .authority
            .safe_mode
            .load(std::sync::atomic::Ordering::Relaxed)
            || intent.is_implicit_image_capture_intent()
                && !user_state.is_implicit_camera_preferred_by_dpm(&intent, flags)
        {
            flags |= MATCH_SYSTEM_ONLY;
        }
        // Original system/root cross-user permission returns directly, and the two explicit
        // direct-boot bits avoid an unlocking-state query. This is not the public APP surface.
        let candidates = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: intent.query(),
            kind: crate::native_package_state::manifest::ComponentKind::Activity,
            flags,
            user_id: user,
            calling_uid: caller,
        });
        let candidates: Vec<_> = candidates
            .into_iter()
            .filter(|component| {
                !snapshot
                    .visibility_state
                    .is_hidden_until_installed(&component.package_name)
                    || user_state.state(&component.package_name).installed
            })
            .collect();
        Ok(
            super::resolve_intent_helper::choose_direct_activity(&candidates, "default permission")
                .map_err(illegal_state)?
                .map(|component| {
                    native_framework::native_intent::ComponentName::new(
                        &component.package_name,
                        &component.class_name,
                    )
                    .flatten_to_string()
                }),
        )
    }

    fn r#getDefaultPermissionServicePackages(
        &self,
        action: &str,
        default_category: bool,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        let caller = Self::transaction_caller_uid()?;
        // This narrow internal operation belongs to DefaultPermissionGrantPolicy, which runs
        // in system_server. It is not the public app query surface and must not expose a new
        // cross-user metadata capability to arbitrary Binder callers.
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "Default permission policy input requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        // ComputerEngine.enforceCrossUserOrProfilePermission returns at system/root. Both
        // explicit direct-boot bits below also skip the unlocking-state lookup in updateFlags.
        let snapshot = self.snapshot()?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter authority is unavailable"))?;
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE,
            MATCH_SYSTEM_ONLY, MATCH_UNINSTALLED_PACKAGES,
        };
        let mut flags =
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_UNINSTALLED_PACKAGES;
        if self
            .authority
            .safe_mode
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let mut intent = native_framework::native_intent::Intent::with_action(action);
        if default_category {
            intent.add_category("android.intent.category.DEFAULT");
        }
        let results = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: intent.query(),
            kind: crate::native_package_state::manifest::ComponentKind::Service,
            flags,
            user_id: user,
            calling_uid: caller,
        });
        // Keep system-package classification in the policy's PackageManagerWrapper. Do not
        // filter here, collapse multiple components, choose the first package, or launch it.
        let user_state = snapshot.user_states.registry(user);
        // generateServiceInfo's checkUseInstalledOrHidden still applies after component
        // matching: this policy does not request MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS.
        Ok(results
            .into_iter()
            .filter(|component| {
                !snapshot
                    .visibility_state
                    .is_hidden_until_installed(&component.package_name)
                    || user_state.map_or(false, |state| {
                        state.state(&component.package_name).installed
                    })
            })
            .map(|component| component.package_name)
            .collect())
    }

    fn r#hasSystemFeature(&self, name: Option<&str>, version: i32) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        Ok(name.map_or(false, |name| snapshot.features.has(name, version)))
    }

    fn r#hasSystemUidErrors(&self) -> binder::Result<bool> {
        // API-34 IPackageManagerBase's deprecated implementation is a literal false. The
        // Binder transaction still occurs at ATMS's original AppGlobals call boundary.
        Ok(false)
    }

    fn r#hasSha256SigningCertificate(
        &self,
        package: &str,
        certificate: &[u8],
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let caller = transaction.calling_uid() as i32;
        let snapshot = self.snapshot()?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority unavailable"))?;
        if manifests.package(package).is_none()
            && !snapshot
                .active_apex_manifests
                .as_ref()
                .map_or(false, |apex| apex.package(package).is_some())
        {
            return Ok(false);
        }
        let Some(setting) = snapshot.settings.package(package) else { return Ok(false); };
        if snapshot
            .visibility()?
            .filter_app_access(
                package,
                caller,
                transaction.calling_uid() / PER_USER_RANGE,
                true,
            )
            .map_err(|e| illegal_state(e.to_string()))?
        {
            return Ok(false);
        }
        Ok(setting.has_sha256_signing_certificate(certificate))
    }

    fn r#getApplicationInfo(&self, package: &str, flags: i64, user_id: i32) -> binder::Result<Option<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeApplicationInfo::NativeApplicationInfo>>{
        use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeApplicationInfo::NativeApplicationInfo;
        const MATCH_ALL: i64 = 0x0002_0000;
        // MATCH_ALL does not select a different ApplicationInfo projection. Keep the original
        // flags for Computer's user, visibility and installed-state lookup below.
        let projection_flags = flags & !MATCH_ALL;
        if !matches!(projection_flags, 0 | 0x80 | MATCH_UNINSTALLED_PACKAGES | 0x0000_0400 | 0x0000_8000 | 0x000c_0000 | 0x1000_0400 | 0x1000_0000
            | 0x0010_0000 | 0x0040_0000 | 0x000c_2200) {
            return Err(illegal_state(format!(
                "ApplicationInfo flags {flags:#x} are unfinished"
            )));
        }
        let caller = Self::transaction_caller_uid()?;
        let Some(ApplicationInfoLookup { snapshot: computer, name, user, caller, framework_fallback }) =
            lookup_application_info(&self.authority, &self.metadata, Some(package), flags, caller, user_id)?
            else { return Ok(None); };
        let snapshot = &computer.state;
        // PackageInfoUtils.generateApplicationInfo constructs a fresh ApplicationInfo after
        // Computer's lookup. ActivityThread compares this original timestamp only if a cached
        // resource-only LoadedApk needs its directories updated.
        let create_timestamp = i64::try_from(native_framework::native_handler_runtime::uptime_millis())
            .map_err(|_| illegal_state("ApplicationInfo creation uptime overflow"))?;
        let (public_flags, _private_flags, enabled) = super::launcher_apps_consumer::application_observables(
            snapshot, if framework_fallback { "android" } else { &name }, flags as u32, user)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority unavailable"))?;
        if framework_fallback {
            let setting = snapshot
                .settings
                .package("android")
                .ok_or_else(|| illegal_state("Framework ApplicationInfo unavailable"))?;
            let framework = manifests.package("android")
                .ok_or_else(|| illegal_state("Framework ApplicationInfo unavailable"))?;
            return Ok(Some(NativeApplicationInfo {
                packageName: "android".to_owned(),
                systemApp: setting.is_system(),
                privilegedApp: setting.is_privileged(),
                uid: setting.app_id() as i32,
                signedWithPlatformKey: true,
                volumeUuid: setting.volume_uuid().map(str::to_owned),
                versionCode: framework.version_code as i32,
                targetSdkVersion: framework.target_sdk_version,
                createTimestamp: create_timestamp,
                enabled,
                flags: public_flags,
                category: snapshot.fallback_application_category("android"),
                enabledSetting: snapshot.user_states.registry(user)
                    .map_or(0, |state| state.enabled_state("android")),
                onBackInvokedCallbackEnabled: framework.application_enable_on_back_invoked_callback,
                ..Default::default()
            }));
        }
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        let Some(manifest) = manifests.package(&name) else {
            // Original generatePackageInfo's new ApplicationInfo + delegate copy. Only
            // persisted flags/UID/version and per-user enabledSetting are populated;
            // absent parsed resources/volume/targetSdk stay genuinely absent/default.
            return Ok(Some(NativeApplicationInfo {
                packageName: name.clone(), systemApp: setting.is_system(),
                privilegedApp: setting.is_privileged(),
                uid: user_id.wrapping_mul(PER_USER_RANGE as i32)
                    .wrapping_add((setting.app_id() % PER_USER_RANGE) as i32),
                signedWithPlatformKey: setting.private_flags() & (1 << 20) != 0,
                versionCode: setting.version_code() as i32, createTimestamp: create_timestamp,
                enabled,
                flags: public_flags,
                category: snapshot.fallback_application_category(&name),
                enabledSetting: snapshot.user_states.registry(user)
                    .map_or(0, |state| state.enabled_state(&name)),
                ..Default::default()
            }));
        };
        // ComputerEngine.resolveExternalPackageName follows the selected parsed package:
        // renamed packages keep its actual name; static libraries expose the manifest name.
        let package_name = if manifest.static_shared_library_name.is_some() {
            manifest.manifest_package_name.clone()
        } else {
            manifest.package_name.clone()
        };
        let uid = user_id
            .wrapping_mul(PER_USER_RANGE as i32)
            .wrapping_add((setting.app_id() % PER_USER_RANGE) as i32);
        // Java's generated ApplicationInfo carries resource paths independently of GET_META_DATA.
        // NMS.fixNotification and SBN.getPackageContext need the original resource paths.
        // generateApplicationInfo writes Setting.usesLibraryFiles AFTER updateApplicationInfo,
        // including when GET_SHARED_LIBRARY_FILES is absent. Preserve that final projection.
        let resources = if matches!(projection_flags, 0 | 0x80 | MATCH_UNINSTALLED_PACKAGES | 0x400 | 0x1000_0000) {
            // PackageInfoUtils still generates ApplicationInfo resource/code paths
            // with zero flags, SBN's MATCH_UNINSTALLED_PACKAGES and fixNotification's
            // MATCH_DEBUG_TRIAGED_MISSING. Project the selected ApplicationInfo, without
            // ResourceAsset's later installed/hidden/runtime-record checks. No APK/image
            // is opened here; split indices still use the original shared metadata algorithm.
            Some(Self::application_resource_fields_from_snapshot(snapshot, &name, user)?)
        } else if projection_flags & 0x400 != 0 {
            Some(self.application_resources_from_snapshot(snapshot, &name, user, caller)?)
        } else {
            None
        };
        // ScanPackageUtils.applyPolicy's current-signer comparison, not legacy lineage checks
        // and not a persisted privateFlags assumption. Reuse Package's current signer authority.
        let signed_with_platform_key = name == "android"
            || snapshot
                .settings
                .package("android")
                .map_or(false, |platform| platform.signatures_match_exactly(setting));
        Ok(Some(NativeApplicationInfo {
            packageName: package_name,
            systemApp: setting.is_system(),
            privilegedApp: setting.is_privileged(),
            uid,
            resources,
            volumeUuid: setting.volume_uuid().map(str::to_owned),
            signedWithPlatformKey: signed_with_platform_key,
            versionCode: manifest.version_code as i32,
            targetSdkVersion: manifest.target_sdk_version,
            createTimestamp: create_timestamp,
            enabled,
            flags: public_flags,
            category: snapshot.application_category(manifest, setting),
            metadata: super::launcher_apps_consumer::application_metadata(Some(manifest), flags as u32),
            enabledSetting: snapshot.user_states.registry(user)
                .map_or(0, |state| state.enabled_state(&name)),
            onBackInvokedCallbackEnabled: manifest.application_enable_on_back_invoked_callback,
        }))
    }

    fn r#getDefaultPermissionPackages(&self) -> binder::Result<Vec<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeDefaultPermissionPackage::NativeDefaultPermissionPackage>>
    {
        let caller = Self::transaction_caller_uid()?;
        // ComputerEngine.getInstalledPackages checks instant identity before User.exists.
        {
            let snapshot = self.snapshot()?;
            if Self::caller(&snapshot, caller)?.is_instant_app() {
                return Ok(Vec::new());
            }
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        let match_any_user = caller / PER_USER_RANGE as i32 == 0
            && sources
                .users
                .system_user_has_profile()
                .map_err(illegal_state)?;
        (sources.user_is_unlocking_or_unlocked)(0).map_err(illegal_state)?;
        if caller / PER_USER_RANGE as i32 != 0
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS",
            )? != 0
        {
            let message = format!("get installed packages: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user 0.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(message),
            ));
        }
        self.authority
            .default_permission_packages_body(sources.permissions.as_ref(), match_any_user, None)
            .map_err(illegal_state)
    }

    fn r#getInstalledPackagePermissionsAsUser(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<NativeInstalledPackageInfo>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.installed_package_permissions(&self.metadata, flags, user_id)
    }
    fn r#getInstalledPackageInfos(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<NativePackageInfo>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.installed_package_infos(&self.metadata, flags, user_id)
    }
    fn r#getPackageInfoOriginal(&self, name: Option<&[u16]>, flags: i64, user_id: i32)
        -> binder::Result<Option<NativePackageInfo>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.package_info_original(&self.metadata, name, flags, user_id)
    }
    fn r#getPackageUidWithFlags(&self,name:Option<&str>,flags:i64,user_id:i32)->binder::Result<i32>{
        let computer=self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        get_package_uid_flags(&computer,&self.metadata,name,user_id,flags)
    }
    fn r#queryShortcutActivities(&self,package:&str,class:Option<&str>,main:bool,flags:i64,user:i32)
        ->binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeShortcutActivity::NativeShortcutActivity>>{
        super::launcher_apps_consumer::NativeLauncherAppsPackageAdapter::from_captured(
            self.authority.clone(),self.metadata.clone()).shortcut_query_original(package,class,main,flags,user)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#getShortcutActivityMetadata(&self,package:&str,class:&str,user:i32)
        ->binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeShortcutActivity::NativeShortcutActivity>>{
        super::launcher_apps_consumer::NativeLauncherAppsPackageAdapter::from_captured(
            self.authority.clone(),self.metadata.clone()).shortcut_metadata_original(package,class,user)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#getPackagesHoldingPermissions(&self, permissions: &[String], flags: i64, user_id: i32)
        -> binder::Result<Vec<NativeInstalledPackageInfo>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.packages_holding_permissions(&self.metadata, permissions, flags, user_id)
    }

    fn r#getPackagePermissionsAsUser(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<NativeInstalledPackageInfo>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.package_permissions_as_user(&self.metadata, package_name, user_id)
    }

    fn r#getNameForUid(&self, uid: i32) -> binder::Result<Option<String>> {
        let caller = Self::transaction_caller_uid()?;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.state.name_for_uid_for_caller(uid, caller)
    }

    fn r#querySystemResourceActivities(&self, action: &str, user_id: i32) -> binder::Result<Vec<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeResourceActivity::NativeResourceActivity>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.system_resource_activities(&self.metadata, action, user_id)
    }
    fn r#queryUpgradeSetupActivities(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<String>> {
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.upgrade_setup_activities(&self.metadata, flags, user_id)
    }

    fn r#querySmsApplicationComponents(&self, action: &str, kind: i32,
        data_uri: Option<&str>, mime_type: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Vec<NativeSmsApplicationComponent>> {
        // Each of SmsApplication's seven PackageManager calls selects a fresh Computer at
        // its original Binder entry, preserving mutation/visibility between calls.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        computer.sms_application_components(&self.metadata, action, kind, data_uri, mime_type,
            flags, user_id)
    }

    fn r#getServiceInfo(&self, package: &str, class_name: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<service_queries::NativeServiceResolveInfo>> {
        self.component_service_info(package, class_name, flags, user_id)
    }

    fn r#getUsageInstalledPackagesAsUser(
        &self,
        user_id: i32,
    ) -> binder::Result<Vec<NativeUsageInstalledPackageInfo>> {
        // IPackageManager.getInstalledPackages captures a Computer before its method body.
        // Keep that one generation across the original live User/Context flag queries.
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        if Self::caller(&snapshot, caller)?.is_instant_app() {
            return Ok(Vec::new());
        }
        // This owner-specific projection is exposed only to UsageStatsService in system_server,
        // not as an alternate public PackageManager API for arbitrary application callers.
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "UsageStats installed-package query requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        // updateFlagsForPackage promotes MATCH_UNINSTALLED_PACKAGES for a system-user caller
        // with a profile. updateFlags then reads the live target-user unlocking state.
        let match_any_user = sources
            .users
            .system_user_has_profile()
            .map_err(illegal_state)?;
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        snapshot
            .usage_installed_packages_body(user, caller, match_any_user)
            .map_err(illegal_state)
    }

    fn r#getAppStandbyInstalledPackagesForSystemUser(
        &self,
    ) -> binder::Result<Vec<NativeAppStandbyInstalledPackage>> {
        // A single Computer is captured before UserManager/Context's live flag stage.
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        if Self::caller(&snapshot, caller)?.is_instant_app() {
            return Ok(Vec::new());
        }
        if !matches!(caller, 0 | 1000) {
            return Err(security("AppStandby Package query requires system or root"));
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        // MATCH_DISABLED_COMPONENTS has no direct-boot bits. updateFlagsForPackage reads
        // the live User authority even though no component field is projected here.
        (sources.user_is_unlocking_or_unlocked)(0).map_err(illegal_state)?;
        snapshot
            .app_standby_installed_packages_for_system_user(caller)
            .map_err(illegal_state)
    }

    fn r#getAppStandbyInstalledSystemApplications(
        &self,
    ) -> binder::Result<Vec<NativeAppStandbyInstalledApplication>> {
        let snapshot = self.snapshot()?.clone();
        let caller = Self::transaction_caller_uid()?;
        if Self::caller(&snapshot, caller)?.is_instant_app() {
            return Ok(Vec::new());
        }
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "AppStandby Application query requires system or root",
            ));
        }
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        // SYSTEM_PACKAGE_FLAGS supplies both direct-boot match bits, so updateFlagsForApplication
        // does not consult User's unlocking state. MATCH_ANY_USER still enforces cross-user access;
        // this internal endpoint admits only system/root and retains that caller identity.
        snapshot
            .app_standby_installed_system_applications(caller)
            .map_err(illegal_state)
    }

    fn r#getDefaultPermissionPackage(&self, package_name: &str) -> binder::Result<Option<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeDefaultPermissionPackage::NativeDefaultPermissionPackage>>{
        let caller = Self::transaction_caller_uid()?;
        // getPackageInfo does not use getInstalledPackages' early instant-caller rejection.
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(0).map_err(illegal_state)? {
            return Ok(None);
        }
        let match_any_user = caller / PER_USER_RANGE as i32 == 0
            && sources
                .users
                .system_user_has_profile()
                .map_err(illegal_state)?;
        (sources.user_is_unlocking_or_unlocked)(0).map_err(illegal_state)?;
        if caller / PER_USER_RANGE as i32 != 0
            && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS",
            )? != 0
        {
            let message = format!("get package info: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user 0.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(message),
            ));
        }
        self.authority
            .default_permission_packages_body(
                sources.permissions.as_ref(),
                match_any_user,
                Some(package_name),
            )
            .map(|packages| packages.into_iter().next())
            .map_err(illegal_state)
    }

    fn r#checkPermission(
        &self,
        permission_name: Option<&str>,
        package_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let permissions = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .as_ref()
            .map(|sources| sources.permissions.clone())
            .ok_or_else(|| illegal_state("Package Permission source missing before publication"))?;
        // PMS adds neither cross-user enforcement nor an identity clear here. Permission's
        // original entry owns null/user checks, visibility and the shared shell delegate.
        permissions.check_package_permission(package_name, permission_name, user_id)
    }

    fn r#checkUidPermission(&self, permission_name: &str, uid: i32) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let permissions = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .as_ref()
            .map(|sources| sources.permissions.clone())
            .ok_or_else(|| illegal_state("Package Permission source missing before publication"))?;
        permissions.check_uid_permission(uid, permission_name)
    }

    fn r#getDeclaredPermissions(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<NativePackageDeclaredPermissions>> {
        query_declared_permissions(&self.authority, &self.metadata, package_name, None, user_id)
            .map(|info| {
                info.map(|info| NativePackageDeclaredPermissions {
                    r#permissions: info.permissions.map(|permissions| {
                        permissions
                            .into_iter()
                            .map(|permission| {
                                Some(NativePackagePermissionDeclaration {
                                    r#name: permission.name,
                                    r#group: permission.group,
                                    r#flags: permission.flags as i32,
                                })
                            })
                            .collect()
                    }),
                    r#requestedPermissions: info
                        .requested_permissions
                        .map(|names| names.into_iter().map(Some).collect()),
                })
            })
    }

    fn r#getPackageInfo(
        &self,
        package_name: Option<&str>,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Option<NativePackageInfo>> {
        use crate::native_package_state::component_resolver::{
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_DISABLED_COMPONENTS,
            MATCH_SYSTEM_ONLY,
        };
        const HEADLESS_SYSTEM_APP_FLAGS: i64 = MATCH_DIRECT_BOOT_AWARE as i64
            | MATCH_DIRECT_BOOT_UNAWARE as i64 | MATCH_SYSTEM_ONLY as i64 | MATCH_DISABLED_COMPONENTS as i64;
        if !matches!(flags, 0 | 0x80 | 0x0040_0000 | 0x4000_0000 | HEADLESS_SYSTEM_APP_FLAGS) {
            return Err(illegal_state(format!(
                "PackageInfo flags {flags:#x} are unfinished"
            )));
        }
        let sources = if flags & 0x0040_0000 != 0 {
            let sources = self.metadata.lock()
                .map_err(|_| illegal_state("Package metadata source lock poisoned"))?.clone()
                .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
            let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
            if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
            let transaction = BinderTransactionContext::capture();
            let caller = transaction.calling_uid() as i32;
            let recents = || -> binder::Result<bool> {
                if !(sources.is_caller_recents)(caller).map_err(illegal_state)? { return Ok(false); }
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                let calling_user = transaction.calling_uid() / PER_USER_RANGE;
                Ok((sources.current_user_id)()? == calling_user as i32
                    && sources.users.is_same_profile_group(calling_user, user).map_err(illegal_state)?)
            };
            let require_same_user = !recents()?;
            if (require_same_user || transaction.calling_uid() / PER_USER_RANGE != user)
                && !matches!(caller, 0 | 1000)
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")? != 0 {
                let message = format!("MATCH_ANY_USER flag requires INTERACT_ACROSS_USERS permission: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
                return Err(security(message));
            }
            (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            // getPackageInfo has no ApplicationInfo's additional Recents exemption.
            if transaction.calling_uid() / PER_USER_RANGE != user
                && !matches!(caller, 0 | 1000)
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
                && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")? != 0 {
                let message = format!("get package info: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user_id}.");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
                return Err(security(message));
            }
            sources
        } else {
            let Some(sources) = self.package_info_query_sources(user_id)? else { return Ok(None); };
            sources
        };
        let user = user_id as u32;
        let caller = Self::transaction_caller_uid()?;
        let snapshot = self.snapshot()?;
        // Original null key reaches getPackageInfoInternalBody after user/flag/cross-user
        // checks. Its renamed/static-library/package maps have no null entry. Do not
        // normalize it to empty, preempt the IPC, or query ApplicationInfo separately.
        let Some(package_name) = package_name else { return Ok(None); };
        let name = snapshot
            .resolve_internal_package_name(package_name, None, caller)
            .map_err(illegal_state)?;
        // MATCH_APEX exposes the original container manifest from this same Package scan;
        // APKs inside an APEX still use the ordinary parsed-package authority.
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let manifest = manifests.package(&name);
        let manifest = if manifest.is_none() && flags & 0x4000_0000 != 0 {
            snapshot.active_apex_manifests.as_ref()
                .ok_or_else(|| illegal_state("Package active-APEX authority is unavailable"))?
                .package(&name)
        } else { manifest };
        let Some(manifest) = manifest else { return Ok(None); };
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        if snapshot.filter_shared_library_metadata(&name, caller, user).map_err(illegal_state)?
        {
            return Ok(None);
        }
        let visibility = snapshot.visibility()?;
        if visibility
            .filter_app_access(&name, caller, user, false)
            .map_err(|error| illegal_state(error.to_string()))?
        {
            return Ok(None);
        }
        // generatePackageInfo repeats the live User existence and visibility decisions.
        if !sources.users.exists(user).map_err(illegal_state)?
            || visibility
                .filter_app_access(&name, caller, user, false)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            return Ok(None);
        }
        let installed = snapshot.user_states.state(user, &name).unwrap_or_default().installed;
        if !installed && snapshot.visibility_state.is_hidden_until_installed(&name)
            || flags & 0x0040_0000 == 0
                && !snapshot.user_states.is_available_for_installed_query(user, &name) {
            return Ok(None);
        }
        // This PackageInfo query does not request component arrays. Both
        // direct-boot kinds and disabled components apply to their own query.
        if flags & MATCH_SYSTEM_ONLY as i64 != 0 && !setting.is_system() {
            return Ok(None);
        }
        if flags & 0x4000_0000 == 0 {
            return super::launcher_apps_consumer::package_info_from_snapshot(
                &snapshot, &name, flags as u32, user).map(Some)
                .map_err(native_binder_failure_sdk::callback_failure_to_status);
        }
        // The existing MATCH_APEX producer below remains unchanged for its
        // selected legacy fields; new Home readers do not select that branch.
        // PackageInfoUtils generates from the parsed package, not Settings' version cache.
        // None of the admitted flags selects GID/Permission/Signing queries.
        let application_metadata = super::launcher_apps_consumer::application_metadata(Some(manifest), flags as u32);
        Ok(Some(NativePackageInfo {
            versionCode: manifest.version_code,
            versionName: manifest.version_name.clone(),
            applicationMetadata: application_metadata,
            systemApp: setting.is_system(),
            restrictedAccountType: manifest.restricted_account_type.clone(),
            applicationInfo: Some(
                native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
                    NativePackageApplicationInfo::NativePackageApplicationInfo {
                        name: manifest.application_class_name.clone(),
                        packageName: Some(manifest.package_name.clone()),
                        targetSdkVersion: manifest.target_sdk_version,
                        category: snapshot.application_category(manifest, setting),
                        // Original generateApplicationInfo -> initForUser. Package scan
                        // assigns ParsedPackage.uid from this same PackageSetting.appId;
                        // do not issue another query or reuse a caller/receiver UID.
                        uid: native_framework::native_user_handle::get_uid(user_id, setting.app_id() as i32),
                        ..Default::default()
                    }),
            ..Default::default()
        }))
    }

    fn r#getPackageIdentity(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<NativePackageIdentity>> {
        if package_name.is_empty() {
            return Err(illegal_argument("packageName must be non-empty"));
        }
        let calling_uid = Self::transaction_caller_uid()?;
        let user_id = u32::try_from(calling_uid)
            .map_err(|_| illegal_state("Binder supplied a negative caller UID"))?
            / PER_USER_RANGE;
        let snapshot = self.snapshot()?;
        let caller = Self::caller(&snapshot, calling_uid)?;
        Self::identity_if_visible(&snapshot, package_name, user_id, &caller, false)
    }

    fn r#getPackageNamesForUid(&self, uid: i32) -> binder::Result<Option<Vec<Option<String>>>> {
        let calling_uid = Self::transaction_caller_uid()?;
        let snapshot = self.snapshot()?.clone();
        original_package_names_for_uid(&snapshot, uid, calling_uid)
    }

    fn r#getPackagesForUid(&self, uid: i32) -> binder::Result<Vec<NativePackageIdentity>> {
        let target_uid = u32::try_from(uid)
            .map_err(|_| illegal_argument("uid must be a non-negative Android UID"))?;
        let calling_uid = Self::transaction_caller_uid()?;
        let raw_calling_uid = u32::try_from(calling_uid)
            .map_err(|_| illegal_state("Binder supplied a negative caller UID"))?;
        let caller_user_id = raw_calling_uid / PER_USER_RANGE;
        let target_user_id = target_uid / PER_USER_RANGE;
        let cross_user = caller_user_id != target_user_id;
        let trusted_cross_user = matches!(calling_uid, 0 | 1000);
        if cross_user && !trusted_cross_user {
            return Err(security(format!(
                "UID {calling_uid} may not query package identity for user {target_user_id}"
            )));
        }

        let snapshot = self.snapshot()?;
        let caller = Self::caller(&snapshot, calling_uid)?;
        let mut identities = Vec::new();
        let app_id = if super::is_sdk_sandbox_uid(uid) {
            snapshot
                .uid_owners
                .base_sdk_sandbox_uid()
                .map_err(|error| illegal_state(error.to_string()))? as u32
                % PER_USER_RANGE
        } else {
            target_uid % PER_USER_RANGE
        };
        if caller.is_instant_app() && snapshot.settings.shared_user_name(app_id).is_some() {
            return Ok(identities);
        }
        // Preserve the original SharedUserSetting member traversal, not packages.list sorting.
        for package_name in snapshot
            .settings
            .package_names_in_persisted_order()
            .map_err(illegal_state)?
        {
            if snapshot
                .settings
                .package(&package_name)
                .map_or(true, |setting| setting.app_id() != app_id)
            {
                continue;
            }
            if let Some(identity) = Self::identity_if_visible(
                &snapshot,
                &package_name,
                target_user_id,
                &caller,
                cross_user,
            )? {
                identities.push(identity);
            }
        }
        Ok(identities)
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

#[derive(Debug)]
enum ResolveActivityBoundary {
    HighFlags(i64),
    IncompleteComponent,
    Unpaired(&'static str),
}
impl std::fmt::Display for ResolveActivityBoundary {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HighFlags(flags) => write!(output,
                "Native resolveActivity high flag bits are not paired: {flags:#x}"),
            Self::IncompleteComponent => output.write_str(
                "Native resolveActivity wire has incomplete component identity"),
            Self::Unpaired(path) => write!(output, "Native resolveActivity {path} is not paired"),
        }
    }
}
impl std::error::Error for ResolveActivityBoundary {}

fn resolve_activity_unpaired(path: &'static str) -> Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(
        native_framework::native_handler_runtime::CallbackFailure::new(
            ResolveActivityBoundary::Unpaired(path)))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
