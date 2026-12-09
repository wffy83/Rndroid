// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Computer.queryIntentActivities for the original Connectivity and SafetyCenter resource APK actions.
//! This fixed Intent has no data, selector, package or component and is not a web/camera Intent.
use super::Computer;
use super::super::package_binder::MetadataSources;
use binder::{ExceptionCode, Status};
use native_framework::native_binder_process::BinderTransactionContext;
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver, IntentQuery,
    MATCH_SYSTEM_ONLY, MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE};
use crate::native_package_state::manifest::ComponentKind;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeResourceActivity::NativeResourceActivity;

fn failure(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

impl Computer {
    /// Public PM query used by the original focused-Home upgrade-setup check. The fixed
    /// Intent has no data/selector/component/package; matching rows are never fabricated.
    pub(crate) fn upgrade_setup_activities(&self, metadata: &MetadataSources,
        flags: i64, user_id: i32) -> binder::Result<Vec<String>> {
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let sources = metadata.lock().map_err(|_| failure("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| failure("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(failure)? { return Ok(Vec::new()); }
        let state = &self.state;
        let owner_uid = state.uid_owners.normalize_calling_uid(caller)
            .map_err(|error| failure(error.to_string()))?;
        let instant = if state.settings.shared_user_name((owner_uid % 100_000) as u32).is_none() {
            state.settings.active_package_names_for_app_id_in_membership_order(
                (owner_uid % 100_000) as u32).next().map_or(false, |name|
                    state.user_states.state((owner_uid / 100_000) as u32, &name)
                        .unwrap_or_default().instant_app)
        } else { false };
        super::installed_applications::enforce_cross_user(&sources, caller, user_id, false,
            "query intent activities")?;
        if instant {
            return Err(failure("Upgrade setup instant-app query branch is not paired"));
        }
        // MATCH_SYSTEM_ONLY already belongs to the caller's original flags. Non-instant,
        // non-start queries strip instant-visibility bits; no camera/domain override applies.
        let mut flags = flags as u32 & !(0x0080_0000 | 0x0100_0000 | 0x0200_0000);
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            flags |= MATCH_DIRECT_BOOT_AWARE;
            if (sources.user_is_unlocking_or_unlocked)(user).map_err(failure)? {
                flags |= MATCH_DIRECT_BOOT_UNAWARE;
            }
        }
        let intent = IntentQuery { action: Some("android.intent.action.UPGRADE_SETUP".to_owned()),
            ..Default::default() };
        let restrictions = state.user_states.registry(user)
            .ok_or_else(|| failure("Package user restrictions missing"))?;
        if restrictions.has_matching_cross_profile_filter(&intent) {
            return Err(failure("Upgrade setup cross-profile forwarding branch is not paired"));
        }
        let manifests = state.manifests.as_ref().ok_or_else(|| failure("Package manifests missing"))?;
        let apps_filter = state.apps_filter.as_ref().ok_or_else(|| failure("Package AppsFilter missing"))?;
        let rows = ComponentResolver::new(&state.settings, manifests, &state.user_states,
            apps_filter).query(&ComponentQuery { intent, kind: ComponentKind::Activity, flags,
                user_id: user, calling_uid: caller });
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            if user != 0 && row.component_flags & 0x2000_0000 != 0 { continue; }
            let manifest = manifests.package(&row.package_name)
                .ok_or_else(|| failure("Resolved upgrade Activity package missing"))?;
            let component = manifest.components.iter().find(|component|
                component.kind == ComponentKind::Activity && component.class_name == row.class_name)
                .ok_or_else(|| failure("Resolved upgrade Activity missing"))?;
            if component.split_name.as_deref().map_or(false, |name|
                !manifest.split_code_paths.contains_key(name)) {
                return Err(failure("Upgrade setup dynamic-split installer branch is not paired"));
            }
            result.push(format!("{}/{}", row.package_name, row.class_name));
        }
        Ok(result)
    }

    pub(crate) fn system_resource_activities(&self, metadata: &MetadataSources, action: &str, user_id: i32)
        -> binder::Result<Vec<NativeResourceActivity>> {
        // The public Computer overload evaluates filterCallingUid before the body/user lookup.
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let sources = metadata.lock().map_err(|_| failure("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| failure("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(failure)? { return Ok(Vec::new()); }
        let state = &self.state;
        let owner_uid = state.uid_owners.normalize_calling_uid(caller)
            .map_err(|error| failure(error.to_string()))?;
        let instant = if state.settings.shared_user_name((owner_uid % 100_000) as u32).is_none() {
            state.settings.active_package_names_for_app_id_in_membership_order(
                (owner_uid % 100_000) as u32).next().map_or(false, |name|
                    state.user_states.state((owner_uid / 100_000) as u32, &name)
                        .unwrap_or_default().instant_app)
        } else { false };
        super::installed_applications::enforce_cross_user(&sources, caller, user_id, false,
            "query intent activities")?;
        if instant {
            return Err(failure("Resource Activity query instant-app visibility is unfinished"));
        }
        // MATCH_SYSTEM_ONLY is already set; this non-web/non-camera Intent cannot add an
        // instant installer, domain preference or camera-specific override. Direct-boot bits
        // are still obtained from the live User owner at the original flag-update point.
        let flags = MATCH_SYSTEM_ONLY | MATCH_DIRECT_BOOT_AWARE
            | if (sources.user_is_unlocking_or_unlocked)(user).map_err(failure)? {
                MATCH_DIRECT_BOOT_UNAWARE
            } else { 0 };
        let intent = IntentQuery { action: Some(action.to_owned()), ..Default::default() };
        let restrictions = state.user_states.registry(user)
            .ok_or_else(|| failure("Package user restrictions missing"))?;
        // Only matching records enter the real engine. A matching-but-unimplemented forwarding
        // branch is not an empty result or permission denial and cannot be accepted as complete.
        if restrictions.has_matching_cross_profile_filter(&intent) {
            return Err(failure("Resource Activity query matched cross-profile forwarding; original engine is unfinished"));
        }
        let manifests = state.manifests.as_ref().ok_or_else(|| failure("Package manifests missing"))?;
        let apps_filter = state.apps_filter.as_ref().ok_or_else(|| failure("Package AppsFilter missing"))?;
        let query = ComponentQuery { intent, kind: ComponentKind::Activity, flags,
            user_id: user, calling_uid: caller };
        let rows = ComponentResolver::new(&state.settings, manifests, &state.user_states,
            apps_filter).query(&query);
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            if user != 0 && row.component_flags & 0x2000_0000 != 0 { continue; }
            let manifest = manifests.package(&row.package_name)
                .ok_or_else(|| failure("Resolved Activity package missing from same Computer"))?;
            let component = manifest.components.iter().find(|component|
                component.kind == ComponentKind::Activity && component.class_name == row.class_name)
                .ok_or_else(|| failure("Resolved Activity missing from same Computer"))?;
            // Public query enables dynamic split filtering. Do not turn an absent installed
            // split into a valid resource APK; the original installer substitution is unpaired.
            if component.split_name.as_deref().map_or(false, |name|
                !manifest.split_code_paths.contains_key(name)) {
                return Err(failure("Resource Activity dynamic-split installer resolution is unfinished"));
            }
            // ComponentResolver already applies same-snapshot AppsFilter and enabled/installed/
            // direct-boot checks. APEX sourceDir filtering belongs to the original consumer.
            result.push(NativeResourceActivity { packageName: row.package_name,
                sourceDir: manifest.base_apk_path.to_string_lossy().into_owned() });
        }
        Ok(result)
    }
}
