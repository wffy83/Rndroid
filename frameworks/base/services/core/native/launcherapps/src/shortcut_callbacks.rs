// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-instance joins to ShortcutService's two original constructor registrations.
//! These wrappers retain LauncherApps' actual inner listeners, not another listener registry.

use crate::native_launcher_apps_owner::model::*;
use native_handler_runtime::CallbackFailure;
use crate::native_shortcut_state::{ShortcutAuthority, ShortcutPackageListener, ShortcutChangeCallback};
use std::sync::Arc;

fn original(error: LauncherAppsError) -> CallbackFailure {
    match error {
        LauncherAppsError::Original(original) => original,
        error => CallbackFailure::new(error),
    }
}

struct PackageListener(Arc<dyn ShortcutPackageChangeSink>);
impl ShortcutPackageListener for PackageListener {
    fn shortcut_changed(&self, package: &str, user: u32) -> Result<(), CallbackFailure> {
        self.0.on_shortcut_package_changed(package.into(), user).map_err(original)
    }
}

struct ChangeCallback(Arc<dyn ShortcutOwnerEventSink>);
impl ShortcutChangeCallback for ChangeCallback {
    fn shortcuts_added_or_updated(&self, package: &str, shortcuts: &[crate::native_shortcut_state::ShortcutInfo],
        user: u32) -> Result<(), CallbackFailure> {
        self.0.on_shortcut_owner_event(package.into(), user, false, shortcuts).map_err(original)
    }
    fn shortcuts_removed(&self, package: &str, shortcuts: &[crate::native_shortcut_state::ShortcutInfo],
        user: u32) -> Result<(), CallbackFailure> {
        self.0.on_shortcut_owner_event(package.into(), user, true, shortcuts).map_err(original)
    }
}

fn read(info: &crate::native_shortcut_state::ShortcutInfo, removed: bool) -> ShortcutInfo {
    ShortcutInfo { user_id: info.user_id(), id: info.id(), package_name: info.package_name(),
        activity: info.activity().map(|value| crate::native_launcher_apps_owner::model::ComponentName {
            package_name: value.package_name, class_name: value.class_name }),
        last_changed_timestamp: info.last_changed_timestamp(), flags: info.flags(),
        icon_resource_id: info.icon_resource_id(),
        icon_uri: info.icon_uri(), locus_id: info.locus_id(),
        starting_theme_resource_name: info.starting_theme_resource_name(), removed }
}

/// Original addListener: supplied Shortcut Arc is the already-started same LocalService.
pub fn attach_shortcut_package_listener(shortcut: &Arc<ShortcutAuthority>,
    listener: Arc<dyn ShortcutPackageChangeSink>) {
    shortcut.add_listener(Arc::new(PackageListener(listener)));
}

/// Original second constructor call; a failure after the first does not unregister it.
pub fn attach_shortcut_change_callback(shortcut: &Arc<ShortcutAuthority>,
    callback: Arc<dyn ShortcutOwnerEventSink>) {
    shortcut.add_shortcut_change_callback(Arc::new(ChangeCallback(callback)));
}

/// Constructor-captured original LocalService. It is neither an isolated
/// Shortcut authority nor a package/permission mirror in LauncherApps.
pub struct LauncherAppsShortcutAdapter {
    internal: crate::native_shortcut_service::ShortcutServiceInternal,
}
impl LauncherAppsShortcutAdapter {
    pub fn capture() -> Result<Self, LauncherAppsError> {
        crate::native_shortcut_service::ShortcutServiceInternal::get().map(|internal| Self { internal })
            .ok_or_else(|| LauncherAppsError::Original(native_framework::native_throwable_sdk::null_pointer_failure()))
    }
    fn caller(caller: &CallerIdentity) -> crate::native_shortcut_state::CallerIdentity {
        crate::native_shortcut_state::CallerIdentity { uid: caller.uid, pid: caller.pid }
    }
}
fn shortcut_error(cause: crate::native_shortcut_state::ShortcutError) -> LauncherAppsError {
    LauncherAppsError::Original(cause.into_callback_failure())
}
fn unselected<T>(name: &str) -> Result<T, LauncherAppsError> {
    Err(LauncherAppsError::Dependency(format!("NativeBoundary: unselected Shortcut {name} supply is not paired")))
}
impl LauncherAppsShortcutAccess for LauncherAppsShortcutAdapter {
    fn has_shortcut_host_permission(&self, caller: &CallerIdentity, package: &str)
        -> Result<bool, LauncherAppsError> {
        self.internal.has_shortcut_host_permission(Self::caller(caller), package, caller.user_id())
            .map_err(shortcut_error)
    }
    fn get_shortcuts_original(&self, caller: &CallerIdentity, package: &str, calling_user: u32,
        target_user: u32, query_package: Option<&str>, flags: u32) -> Result<Vec<
        native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::NativeShortcutInfo::NativeShortcutInfo>,
        LauncherAppsError> {
        self.internal.get_shortcuts(Self::caller(caller), package, calling_user, target_user, query_package, flags)
            .map_err(shortcut_error)?.iter().map(|info|
                crate::native_shortcut_service::shortcut_info_to_parcel(info).map_err(shortcut_error)).collect()
    }
    fn get_shortcuts(&self, caller: &CallerIdentity, package: &str, calling_user: u32,
        target_user: u32, query: &ShortcutQuery) -> Result<Vec<ShortcutInfo>, LauncherAppsError> {
        if query.changed_since != 0 || query.shortcut_ids.is_some() || query.locus_ids.is_some()
            || query.activity.is_some() { return unselected("non-default query constraints"); }
        self.internal.get_shortcuts(Self::caller(caller), package, calling_user, target_user,
            query.package_name.as_deref(), query.query_flags).map(|items|
                items.iter().map(|info| read(info, false)).collect()).map_err(shortcut_error)
    }
    fn add_launcher_apps_package_listener(&self, listener: Arc<dyn ShortcutPackageChangeSink>)
        -> Result<(), LauncherAppsError> {
        self.internal.add_listener(Arc::new(PackageListener(listener))); Ok(())
    }
    fn add_launcher_apps_shortcut_change_listener(&self, callback: Arc<dyn ShortcutOwnerEventSink>)
        -> Result<(), LauncherAppsError> {
        self.internal.add_shortcut_change_callback(Arc::new(ChangeCallback(callback))); Ok(())
    }
    fn remove_launcher_apps_package_listener(&self) -> Result<(), LauncherAppsError> { unselected("removeListener") }
    fn remove_launcher_apps_shortcut_change_listener(&self) -> Result<(), LauncherAppsError> { unselected("removeChangeCallback") }
    fn pin_shortcuts(&self, _: &CallerIdentity, _: &str, _: u32, _: &str, _: u32, _: &[String])
        -> Result<(), LauncherAppsError> { unselected("pinShortcuts") }
    fn cache_shortcuts(&self, _: &CallerIdentity, _: &str, _: u32, _: &str, _: u32, _: &[String], _: u32, _: bool)
        -> Result<(), LauncherAppsError> { unselected("cacheShortcuts") }
    fn is_pinned_by_caller(&self, _: u32, _: &str, _: &str, _: &str, _: u32)
        -> Result<bool, LauncherAppsError> { unselected("isPinnedByCaller") }
    fn create_shortcut_intents(&self, _: &CallerIdentity, _: u32, _: &str, _: &str, _: &str, _: u32)
        -> Result<Vec<IntentSpec>, LauncherAppsError> { unselected("createShortcutIntents") }
    fn starting_theme_resource_name(&self, _: &CallerIdentity, _: u32, _: &str, _: &str, _: &str, _: u32)
        -> Result<Option<String>, LauncherAppsError> { unselected("startingThemeResourceName") }
}
