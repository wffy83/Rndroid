// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PMS's original instant installer ActivityInfo and ResolveInfo fields.
//! Resolution stays on a captured Computer; these values do not own a resolver or registry.

use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentData, IntentQuery, ResolvedComponent,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_package_state::manifest::ComponentKind;
use std::sync::Arc;

fn unpaired(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

// This is PMS.getInstantAppInstallerLPr's original fixed Intent query, not a generic
// queryIntentActivities replacement. The caller has captured Computer before entering and
// holds the same PMS mutation monitor. Permission checks below can reenter Package, so no
// live snapshot Rust guard is retained across the calls.
pub(super) fn resolve(
    computer: &super::computer::Computer,
    users: &crate::native_user_client::UserSnapshotAuthority,
    permissions: &dyn crate::native_permission_client::PackageInfoPermissionSource,
    is_eng_build: bool,
    safe_mode: bool,
) -> Result<Option<ResolvedComponent>, CallbackFailure> {
    let actions: &[&str] = if is_eng_build {
        &["android.intent.action.INSTALL_INSTANT_APP_PACKAGE_TEST",
          "android.intent.action.INSTALL_INSTANT_APP_PACKAGE"]
    } else {
        &["android.intent.action.INSTALL_INSTANT_APP_PACKAGE"]
    };
    let flags = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | 0x8000_0000
        | if is_eng_build { 0 } else { MATCH_SYSTEM_ONLY };
    let uri = native_framework::native_uri::from_file("foo.apk").map_err(unpaired)?;
    let mut intent = IntentQuery::default();
    intent.categories.insert("android.intent.category.DEFAULT".to_owned());
    intent.data = IntentData::from_uri_for_match(&uri);
    intent.data.mime_type = Some("application/vnd.android.package-archive".to_owned());
    let mut matches = Vec::new();
    for action in actions {
        intent.action = Some((*action).to_owned());
        matches = query_activities(computer, users, &intent, flags, safe_mode)?;
        if !matches.is_empty() { break; }
    }
    // Iterator.remove occurs only after the last selected action has been queried. The
    // original checkPermission is evaluated even on eng, before the eng short circuit.
    let mut index = 0;
    while index < matches.len() {
        let granted = permissions.check_package_permission(
            Some(&matches[index].package_name),
            Some("android.permission.INSTALL_PACKAGES"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0;
        if granted || is_eng_build { index += 1; } else { matches.remove(index); }
    }
    match matches.len() {
        0 => Ok(None),
        1 => Ok(matches.pop()),
        // The original error prints the actual ResolveInfo objects, including their original
        // identity hashes. Do not manufacture that message from component names or addresses.
        _ => Err(unpaired("multiple instant installers require the original ResolveInfo diagnostic")),
    }
}

fn query_activities(
    computer: &super::computer::Computer,
    users: &crate::native_user_client::UserSnapshotAuthority,
    intent: &IntentQuery,
    mut flags: u32,
    safe_mode: bool,
) -> Result<Vec<ResolvedComponent>, CallbackFailure> {
    // Computer's public overload evaluates Binder.getCallingUid before UserManager.exists.
    let caller = BinderTransactionContext::capture().calling_uid() as i32;
    if !users.exists(0).map_err(unpaired)? { return Ok(Vec::new()); }
    let state = &computer.state;
    let visibility = state.visibility().map_err(
        native_framework::native_binder_death::failure::status_to_callback_failure)?;
    if visibility.caller(caller).map_err(|error| unpaired(error.to_string()))?.is_instant_app() {
        return Err(unpaired("instant installer query's instant-caller visibility is not paired"));
    }
    if !matches!(caller, 0 | 1000) {
        return Err(unpaired("instant installer query's non-system cross-user permission is not paired"));
    }
    if safe_mode { flags |= MATCH_SYSTEM_ONLY; }
    // Both direct-boot flags are already supplied; updateFlagsForComponent does not perform
    // another unlocking query. This fixed non-camera Intent has no explicit component/package.
    flags &= !(0x0100_0000 | 0x0200_0000 | 0x0080_0000);
    let user = state.user_states.registry(0)
        .ok_or_else(|| unpaired("instant installer Computer lost user restrictions"))?;
    if user.has_matching_cross_profile_filter(intent) {
        return Err(unpaired("instant installer query's cross-profile result is not paired"));
    }
    let manifests = state.manifests.as_ref()
        .ok_or_else(|| unpaired("instant installer Computer lost parsed packages"))?;
    let apps_filter = state.apps_filter.as_ref()
        .ok_or_else(|| unpaired("instant installer Computer lost AppsFilter"))?;
    let rows = ComponentResolver::new(&state.settings, manifests, &state.user_states, apps_filter)
        .query(&ComponentQuery { intent: intent.clone(), kind: ComponentKind::Activity,
            flags, user_id: 0, calling_uid: caller });
    for row in &rows {
        let manifest = manifests.package(&row.package_name)
            .ok_or_else(|| unpaired("resolved instant installer lost its parsed package"))?;
        if row.activity_split_name.as_ref().map_or(false, |name|
            !manifest.split_code_paths.contains_key(name)) {
            return Err(unpaired("instant installer dynamic-split substitution is not paired"));
        }
    }
    // Native PMS's current constructor rejects a non-null InstantAppResolverConnection before
    // reaching this installer initialization. That original null guard prevents external
    // instant resolution here; it is not a replacement for the future non-null connection.
    Ok(rows)
}

#[derive(Clone, Debug)]
pub(super) struct InstallerActivityInfo {
    pub(super) component: ResolvedComponent,
    // Original ActivityInfo.enabled is stored here; its public result reader is not selected.
    #[allow(dead_code)]
    pub(super) enabled: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct InstallerResolveInfo {
    pub(super) activity_info: Option<Arc<InstallerActivityInfo>>,
    pub(super) priority: i32,
    pub(super) preferred_order: i32,
    pub(super) is_default: bool,
    pub(super) match_value: i32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct InstantAppInstallerFields {
    pub(super) activity: Option<Arc<InstallerActivityInfo>>,
    pub(super) resolve_info: InstallerResolveInfo,
}

impl InstantAppInstallerFields {
    // This is exactly the field-only setUpInstantAppInstallerActivityLP receiver. The PMS
    // caller supplies the already-resolved same ActivityInfo, holds mLock, and invokes its
    // original onChanged after these writes. No resource/permission work occurs here.
    pub(super) fn set_up(&mut self, installer: Option<ResolvedComponent>) {
        let Some(mut installer) = installer else {
            self.activity = None;
            // The original null branch leaves mInstantAppInstallerInfo untouched.
            return;
        };
        installer.component_flags |= 0x0020 | 0x0100;
        installer.exported = true;
        let installer = Arc::new(InstallerActivityInfo { component: installer, enabled: true });
        self.activity = Some(installer.clone());
        self.resolve_info.activity_info = Some(installer);
        self.resolve_info.priority = 1;
        self.resolve_info.preferred_order = 1;
        self.resolve_info.is_default = true;
        self.resolve_info.match_value = 0x0580000 | 0x8000;
    }

    pub(super) fn needs_refresh(&self, modified_package: Option<&str>) -> bool {
        self.activity.as_ref().map_or(true, |activity|
            Some(activity.component.package_name.as_str()) == modified_package)
    }

    // Snapshot.Args snapshots the ActivityInfo field, but ResolveInfo's copy constructor
    // retains the original contained ActivityInfo. Keep those two actual edges distinct.
    pub(super) fn snapped(&self) -> Self {
        Self {
            activity: self.activity.as_ref().map(|activity| Arc::new((**activity).clone())),
            resolve_info: self.resolve_info.clone(),
        }
    }
}
