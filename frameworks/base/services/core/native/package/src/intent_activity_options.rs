// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResolveIntentHelper.queryIntentActivityOptions on one PackageManager snapshot.
use super::{application_resources_from_snapshot, illegal_argument, illegal_state, NativeActivityOption,
    NativeActivityOptionIntent, NativePackageManagerService, PackageSnapshot};
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver, ResolvedComponent,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT, MATCH_SYSTEM_ONLY};
use crate::native_package_state::manifest::{ComponentKind, PackageManifestRegistry};
use native_framework::native_intent::{ComponentName, Intent, IntentFilter};
use native_framework::native_handler_runtime::CallbackFailure;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    {NativeActivityInfo::NativeActivityInfo, NativeActivityQuery::NativeActivityQuery};
use native_utf16::EncodeUtf16 as _;
use std::sync::atomic::Ordering;

struct ActivityOption<'a> {
    pub(super) activity: ResolvedComponent,
    pub(super) filter: Option<&'a IntentFilter>,
    pub(super) specific_index: i32,
}

struct ActivityIntents {
    original: Intent,
    selector: Option<Intent>,
}

impl ActivityIntents {
    fn read(value: &NativeActivityOptionIntent) -> binder::Result<Self> {
        let mime_type = value.resolvedType.as_deref();
        let original = intent(&value.original, mime_type)?;
        let selector = if original.component.is_none() {
            value.selector.as_ref().map(|selector| intent(selector, mime_type)).transpose()?
        } else { None };
        Ok(Self { original, selector })
    }
}

impl<'a> ActivityOption<'a> {
    fn new(snapshot: &'a PackageSnapshot, activity: ResolvedComponent) -> Self {
        let filter = activity.matched_filter_index.and_then(|index| {
            snapshot.manifests.as_ref()?.package(&activity.package_name)?.components.iter()
                .find(|candidate| candidate.kind == ComponentKind::Activity && candidate.class_name == activity.class_name)?
                .intent_filters.get(index)
        });
        Self { activity, filter, specific_index: -1 }
    }

    fn names(&self, component: &ComponentName) -> bool {
        self.activity.application_package_name == component.package_name()
            && self.activity.class_name == component.class_name()
    }
}

/// Reconciles explicit or individually resolved intents with the ordered general query.
/// The caller retains the same Computer, visibility identity and Resolve flags for each lookup.
fn order_activity_options<'a>(
    mut results: Vec<ActivityOption<'a>>,
    caller: Option<&ComponentName>,
    action: Option<&str>,
    specifics: impl IntoIterator<Item = Option<ActivityIntents>>,
    mut resolve_specific: impl FnMut(&ActivityIntents) -> Result<Option<ActivityOption<'a>>, CallbackFailure>,
) -> Result<Vec<ActivityOption<'a>>, CallbackFailure> {
    let mut start = 0;
    for (index, specific) in specifics.into_iter().enumerate() {
        let Some(specific) = specific else { continue; };
        let Some(mut selected) = resolve_specific(&specific)? else { continue; };
        let component = specific.original.component.clone().unwrap_or_else(||
            ComponentName::new(&selected.activity.application_package_name, &selected.activity.class_name));
        let other_action = specific.original.action.as_deref().filter(|candidate| Some(*candidate) != action);
        let mut retained_generic = false;
        let mut position = start;
        while position < results.len() {
            let generic = &results[position];
            let duplicate = generic.names(&component) || match other_action {
                Some(action) => generic.filter.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .actions.contains(action),
                None => false,
            };
            if duplicate {
                let removed = results.remove(position);
                if specific.original.component.is_some() && !retained_generic {
                    // The explicit branch had only ActivityInfo until the first duplicate.
                    selected = removed;
                    retained_generic = true;
                }
            } else {
                position += 1;
            }
        }
        selected.specific_index = index as i32;
        results.insert(start, selected);
        start += 1;
    }

    // Preserve the leading specific rows. In the remaining ordered generic results the
    // first handler for each action wins except the action the caller explicitly requested.
    let mut position = start;
    while position + 1 < results.len() {
        if let Some(filter) = results[position].filter {
            for candidate in &filter.actions {
                if Some(candidate.as_str()) == action { continue; }
                let mut later = position + 1;
                while later < results.len() {
                    if results[later].filter.as_ref().is_some_and(|filter| filter.actions.contains(candidate)) {
                        results.remove(later);
                    } else {
                        later += 1;
                    }
                }
            }
        }
        position += 1;
    }
    if let Some(caller) = caller {
        if let Some(position) = results.iter().position(|result| result.names(caller)) {
            results.remove(position);
        }
    }
    Ok(results)
}

impl NativePackageManagerService {
    pub(super) fn query_intent_activity_options(&self, caller_package: Option<&str>, caller_class: Option<&str>,
        specifics: Option<&[Option<NativeActivityOptionIntent>]>, query: &NativeActivityOptionIntent,
        flags: i64, user: i32) -> binder::Result<Vec<NativeActivityOption>> {
        const GET_RESOLVED_FILTER: u32 = 0x40;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(illegal_state)?;
        let sources = self.metadata.lock().map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        let Ok(user) = u32::try_from(user) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        let caller = Self::transaction_caller_uid()?;
        let caller_component = component(caller_package, caller_class)?;
        let query = ActivityIntents::read(query)?;
        let snapshot = &computer.state;
        let mut flags = u32::try_from(flags).map_err(|_| illegal_argument("Activity options resolve flags exceed Android's enabled bits"))?;
        if self.authority.safe_mode.load(Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        if Self::caller(snapshot, caller)?.is_instant_app() || flags & MATCH_INSTANT != 0 && caller >= 10_000 {
            return Err(unpaired("Package activity options instant-app visibility"));
        }
        flags &= !(0x0100_0000 | 0x0200_0000);
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        Self::enforce_provider_user_permission(&sources, caller, user, "query intent activity options")?;
        let restrictions = snapshot.user_states.registry(user)
            .ok_or_else(|| illegal_state("Package activity options user restrictions missing"))?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let visibility = snapshot.apps_filter.as_ref().ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let resolver = ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, visibility);
        let resolve_flags = |intent: &Intent, flags| {
            if intent.is_implicit_image_capture_intent() && !restrictions.is_implicit_camera_preferred_by_dpm(intent, flags) {
                flags | MATCH_SYSTEM_ONLY
            } else { flags }
        };
        let flags = resolve_flags(&query.original, flags);
        let query_activities = |intents: &ActivityIntents, flags: u32| {
            let matching = intents.selector.as_ref().unwrap_or(&intents.original);
            let mut query = matching.query();
            // ComputerEngine captures the original package restriction before selecting an Intent.
            query.package_name.clone_from(&intents.original.package_name);
            if query.component.is_none() && restrictions.has_matching_cross_profile_filter(&query) {
                return Err(unpaired("Package activity options cross-profile forwarding"));
            }
            let explicit = query.component.is_some();
            let flags = resolve_flags(matching, flags);
            let rows = resolver.query(&ComponentQuery { intent: query, kind: ComponentKind::Activity,
                flags, user_id: user, calling_uid: caller });
            let mut results = Vec::with_capacity(rows.len());
            for row in rows {
                if !explicit && user != 0 && row.component_flags & 0x2000_0000 != 0 { continue; }
                if (explicit && !self.matches_activity_option_intent(manifests, &row, matching, caller)?)
                    || (intents.selector.is_some() && !self.matches_activity_option_intent(
                        manifests, &row, &intents.original, caller)?) {
                    continue;
                }
                if row.activity_split_name.as_ref().is_some_and(|name|
                    manifests.package(&row.package_name).is_some_and(|package| !package.split_code_paths.contains_key(name))) {
                    return Err(unpaired("Package activity options dynamic-split installer"));
                }
                results.push(row);
            }
            Ok(results)
        };

        let results = query_activities(&query, flags | GET_RESOLVED_FILTER)?.into_iter()
            .map(|row| ActivityOption::new(snapshot, row)).collect();
        let specifics = specifics.unwrap_or_default().iter().map(|specific|
            specific.as_ref().map(ActivityIntents::read).transpose())
            .collect::<binder::Result<Vec<_>>>()?;
        let from_status = native_binder_failure_sdk::status_to_callback_failure;
        let options = order_activity_options(results, caller_component.as_ref(), query.original.action.as_deref(),
            specifics, |specific| {
                let original = specific.original.query();
                if original.component.is_some() {
                    // getActivityInfo's explicit lookup does not enforce matching the supplied Intent.
                    return Ok(resolver.query(&ComponentQuery { intent: original, kind: ComponentKind::Activity,
                        flags, user_id: user, calling_uid: caller }).into_iter().next()
                        .map(|row| ActivityOption::new(snapshot, row)));
                }
                let flags = resolve_flags(&specific.original, flags);
                let candidates = query_activities(specific, flags).map_err(from_status)?;
                self.authority.choose_activity_on_computer(&computer, &resolver, &original, flags, 0, user,
                    caller, caller.rem_euclid(100_000) >= 10_000, sources.device_provisioned.as_ref(), candidates).map(|value|
                        value.map(|value| ActivityOption::new(snapshot, value.component))).map_err(from_status)
            }).map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        options.into_iter().map(|value| self.activity_option(snapshot, value, caller, user)).collect()
    }

    fn matches_activity_option_intent(&self, manifests: &PackageManifestRegistry,
        row: &ResolvedComponent, intent: &Intent, caller: i32) -> binder::Result<bool> {
        use crate::native_platform_compat_runtime::CompatApplication;
        let app_id = caller.rem_euclid(100_000) as u32;
        if matches!(app_id, 0 | 1000) || app_id == row.uid % 100_000 { return Ok(true); }
        let Some(package) = manifests.package(&row.package_name) else { return Ok(true); };
        let Some(component) = package.components.iter()
            .find(|component| component.kind == ComponentKind::Activity && component.class_name == row.class_name)
            .filter(|component| !component.intent_filters.is_empty()) else { return Ok(true); };
        let compat = self.authority.explicit_intent_filter_compat.source().map_err(illegal_state)?;
        let application = CompatApplication {
            uid: i32::try_from(row.uid).map_err(|_| illegal_state("ActivityInfo UID exceeds Android range"))?,
            package_name: row.application_package_name.clone(),
            target_sdk_version: row.target_sdk_version,
            version_code: package.version_code,
            debuggable: row.application_flags & 2 != 0,
        };
        let enforce = compat.should_enforce_for_application(&application).map_err(illegal_state)?;
        let query = intent.query();
        if component.intent_filters.iter().any(|filter|
            native_framework::native_intent::intent_filter_match(filter, &query, false).is_some()) {
            return Ok(true);
        }
        if enforce {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "PackageManager", &format!("Intent does not match {}/{}", row.package_name, row.class_name));
        }
        Ok(!enforce)
    }

    fn activity_option(&self, snapshot: &PackageSnapshot, value: ActivityOption<'_>, caller: i32, user: u32)
        -> binder::Result<NativeActivityOption> {
        let activity = value.activity;
        let (label, icon) = snapshot.user_states.component_presentation(user, &activity.package_name,
            &activity.class_name, activity.activity_non_localized_label.as_deref(),
            activity.activity_icon_resource_id as i32);
        let resources = application_resources_from_snapshot(snapshot, &self.authority, &activity.package_name, user, caller)?;
        Ok(NativeActivityOption {
            activity: NativeActivityInfo {
                packageName: activity.application_package_name,
                name: activity.class_name,
                configChanges: activity.activity_config_changes,
                enabled: activity.component_enabled,
                applicationEnabled: activity.application_enabled,
                applicationInstalled: activity.application_installed,
                flags: activity.component_flags as i32,
                exported: activity.exported,
                directBootAware: activity.direct_boot_aware,
                labelResourceId: activity.activity_label_resource_id as i32,
                nonLocalizedLabel: label,
                iconResourceId: icon,
                applicationUid: activity.uid as i32,
                applicationFlags: activity.application_flags as i32,
                applicationPrivateFlags: activity.application_private_flags as i32,
                targetSdkVersion: activity.target_sdk_version,
                applicationCreateTimestamp: native_framework::native_handler_runtime::uptime_millis() as i64,
                applicationName: activity.application_name.map(|value| value.to_utf16_vec()),
                applicationLabelResourceId: activity.application_label_resource_id as i32,
                applicationNonLocalizedLabel: activity.application_non_localized_label.map(|value| value.to_utf16_vec()),
                applicationIconResourceId: activity.application_icon_resource_id as i32,
                applicationResources: Some(resources),
            },
            labelResourceId: activity.resolve_label_resource_id as i32,
            nonLocalizedLabel: activity.resolve_non_localized_label.map(|value| value.to_utf16_vec()),
            iconResourceId: activity.resolve_icon_resource_id as i32,
            roundIconResourceId: activity.resolve_round_icon_resource_id as i32,
            specificIndex: value.specific_index,
        })
    }
}

fn component(package: Option<&str>, class: Option<&str>) -> binder::Result<Option<ComponentName>> {
    match (package, class) {
        (None, None) => Ok(None),
        (Some(package), Some(class)) => Ok(Some(ComponentName::new(package, class))),
        _ => Err(illegal_argument("Incomplete ComponentName in activity options")),
    }
}

fn intent(value: &NativeActivityQuery, mime_type: Option<&str>) -> binder::Result<Intent> {
    let mut intent = Intent { action: value.action.clone(), package_name: value.packageName.clone(),
        component: component(value.componentPackage.as_deref(), value.componentClass.as_deref())?,
        flags: value.intentFlags as u32, ..Intent::default() };
    intent.set_data_and_mime_type(value.dataUri.clone(), mime_type.map(str::to_owned));
    for category in &value.categories { intent.categories.insert(category.clone()); }
    Ok(intent)
}

fn unpaired(value: &'static str) -> binder::Status {
    native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported, value)))
}
