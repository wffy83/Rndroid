// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_shortcut_state::model::*;
use std::path::Path;

/// The original constructor's captured Context/clock/UriGrants fields used by initialization
/// and its mandatory callbacks. Advanced operation capabilities below are not constructor
/// prerequisites. This is a same-Shortcut-owner interface, not a replacement Android manager.
pub trait ShortcutBootHooks: Send + Sync {
    /// Called under the original mLock. Assign each original configuration field at its Java
    /// statement, taking only short storage locks; a later failed read must retain earlier writes.
    fn load_configuration(&self, fields: &std::sync::Mutex<crate::native_shortcut_state::ShortcutConfiguration>)
        -> Result<(), ShortcutError>;
    fn wall_time_millis(&self) -> i64;
    fn elapsed_realtime_millis(&self) -> i64;
    fn is_user_unlocking_or_unlocked(&self, user: i32) -> Result<bool, ShortcutError>;
    /// ShortcutUser's original constructor: same user Context/AppSearch manager, then FgThread.
    fn new_user_fields(&self, user: i32) -> Result<ShortcutUserRuntime, ShortcutError>;
    fn is_safe_mode_enabled(&self) -> Result<bool, ShortcutError>;
    fn build_fingerprint(&self) -> Result<String, ShortcutError>;
    /// Original RemoteException branch returns null; its caller's list dereference is separate.
    fn installed_scan_packages(&self, user: i32) -> Result<Option<Vec<PackageSnapshot>>, ShortcutError>;
    fn scan_package_info(&self, package: &str, user: i32, signing: bool)
        -> Result<Option<PackageSnapshot>, ShortcutError>;
    /// Original separate getApplicationInfo call, not a PackageInfo substitute.
    #[cfg(target_os = "android")]
    fn is_package_installed(&self, package: &str, user: i32) -> Result<bool, ShortcutError>;
    #[cfg(not(target_os = "android"))]
    fn is_package_installed(&self, package: &str, user: i32) -> Result<bool, ShortcutError> {
        self.scan_package_info(package, user, false).map(|info| info.is_some())
    }
    fn manifest_shortcuts(&self, package: &str, user: u32, maximum: u32,
        clear_share_targets: &mut dyn FnMut()) -> Result<Option<Vec<ShortcutInfo>>, ShortcutError>;
    fn log_safe_mode_scan_skipped(&self) -> Result<(), ShortcutError>;
    fn new_package_fields(&self, package: &str, user: u32) -> Result<ShortcutPackageRuntime, ShortcutError>;
    fn post_package_work(&self, package: ShortcutPackageSource, work: ShortcutPackageWork,
        debounced: bool, delay: u64) -> Result<(), ShortcutError>;
    fn post_notify_listeners(&self, owner: std::sync::Arc<crate::native_shortcut_state::ShortcutAuthority>, package: &str,
        user: u32) -> Result<(), ShortcutError>;
    fn post_change_callbacks(&self, owner: std::sync::Arc<crate::native_shortcut_state::ShortcutAuthority>, package: &str, user: u32,
        changed: Option<Vec<ShortcutInfo>>, removed: Option<Vec<ShortcutInfo>>) -> Result<(), ShortcutError>;
    fn protect_package_file(&self, path: &Path) -> Result<(), ShortcutError>;
    fn report_package_file_error(&self, message: &str, path: &Path,
        cause: native_handler_runtime::CallbackFailure) -> Result<(), ShortcutError>;
    fn report_wtf_message(&self, message: &str) -> Result<(), ShortcutError>;
    fn log_package_error(&self, message: &str) -> Result<(), ShortcutError>;
    fn activity_enabled_exported(&self, component: &ComponentName, user: u32, main: bool)
        -> Result<bool, ShortcutError>;
    fn refresh_package_resources(&self, package: &ShortcutPackageObject, user: u32, is_new: bool)
        -> Result<(), ShortcutError>;
    fn fix_shortcut_resources(&self, shortcut: &mut ShortcutInfo) -> Result<(), ShortcutError>;
    fn delete_directory_contents(&self, path: &Path) -> Result<bool, ShortcutError>;
    fn clean_package_bitmap_directory(&self, path: &Path) -> Result<(), ShortcutError>;
    fn log_sharing_shortcut_stats(&self, user: &ShortcutUser) -> Result<(), ShortcutError>;
    fn revoke_all_shortcut_uri_grants(&self) -> Result<(), ShortcutError>;
    fn bind_handler(&self, owner: std::sync::Weak<crate::native_shortcut_state::ShortcutAuthority>,
        handler: native_handler_runtime::Handler) -> Result<(), ShortcutError>;
    fn schedule_dirty_save(&self, owner: std::sync::Arc<crate::native_shortcut_state::ShortcutAuthority>, delay: u64)
        -> Result<(), ShortcutError>;
    /// Original hasCallbacks(mSaveDirtyInfoRunner), followed by removeCallbacks if present.
    fn remove_pending_dirty_save(&self) -> bool;
    /// Original isClockValid followed by Slog.w before publishing a rewound base time.
    fn clock_rewound(&self, now: i64) -> Result<bool, ShortcutError>;
    fn report_wtf(&self, message: &str, original: native_handler_runtime::CallbackFailure)
        -> Result<(), ShortcutError>;
    fn report_locked_user(&self) -> Result<(), ShortcutError>;
    #[cfg(target_os = "android")]
    fn has_access_shortcuts(&self, caller: CallerIdentity) -> Result<bool, ShortcutError>;
    #[cfg(target_os = "android")]
    fn home_role_holder(&self, user: u32) -> Result<Option<String>, ShortcutError>;
    #[cfg(target_os = "android")]
    fn stat_start_time(&self) -> i64;
    #[cfg(target_os = "android")]
    fn log_duration_stat(&self, event: i32, start: i64) -> Result<(), ShortcutError>;
}

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct ManifestShortcutSnapshot {
    pub shortcuts: Vec<ShortcutInfo>,
    pub share_targets: Vec<ShareTarget>,
}

/// Package/User/AMS/Role/Usage/URI facts consumed by ShortcutService without moving authority.
pub trait ShortcutEnvironment: Send + Sync {
    fn wall_time_millis(&self) -> i64;
    fn elapsed_realtime_millis(&self) -> i64;
    fn locale_tags(&self, user_id: u32) -> String;
    fn build_fingerprint(&self) -> String;
    fn is_low_ram_device(&self) -> bool;
    fn display_density(&self) -> f32;
    fn shortcut_manager_constants(&self) -> Option<String>;

    fn is_user_unlocked(&self, user_id: u32) -> bool;
    fn package_uid(&self, package_name: &str, user_id: u32) -> Option<u32>;
    fn package_snapshot(&self, package_name: &str, user_id: u32) -> Option<PackageSnapshot>;
    fn installed_packages(&self, user_id: u32) -> Vec<PackageSnapshot>;
    fn is_ephemeral_app(&self, package_name: &str, user_id: u32) -> bool;
    fn is_package_visible(&self, calling_uid: u32, package_name: &str, user_id: u32) -> bool;
    fn is_removed_package_visible(
        &self,
        calling_uid: u32,
        user_id: u32,
        visibility_allow_list: Option<&[u8]>,
    ) -> bool;
    fn is_recents_uid(&self, uid: u32) -> bool;
    fn is_activity_enabled_exported(&self, activity: &ComponentName, user_id: u32) -> bool;
    fn publisher_main_activity(&self, package_name: &str, user_id: u32) -> Option<ComponentName>;
    fn parse_manifest_shortcuts(
        &self,
        package_name: &str,
        user_id: u32,
        max_shortcuts_per_activity: u32,
    ) -> Result<ManifestShortcutSnapshot, ShortcutError>;

    fn has_permission(&self, uid: u32, permission: &str) -> bool;
    fn uid_process_state(&self, uid: u32) -> i32;
    fn default_launcher(&self, user_id: u32) -> Option<String>;
    fn chooser_package(&self) -> Option<String>;
    fn parent_or_self_user_id(&self, user_id: u32) -> u32;
    fn pin_confirmation_activity(
        &self,
        launcher_package: &str,
        launcher_user_id: u32,
        request_type: i32,
    ) -> Option<ComponentName>;
    fn report_shortcut_used(&self, package_name: &str, shortcut_id: &str, user_id: u32);
    fn grant_shortcut_uri(
        &self,
        launcher_package: &str,
        launcher_user_id: u32,
        publisher_uid: u32,
        uri: &str,
    ) -> Result<(), ShortcutError>;
    fn revoke_all_shortcut_uri_grants(&self);
    fn send_pin_confirmation(
        &self,
        confirmation: crate::native_shortcut_state::pin::PinConfirmation,
    ) -> Result<bool, ShortcutError>;
    fn accept_app_widget_pin(
        &self,
        launcher_uid: u32,
        launcher_package: &str,
        launcher_user_id: u32,
        request: &PinRequest,
        options: Option<&IntentSpec>,
    ) -> Result<bool, ShortcutError>;
}

/// Shared AppSearch owner adapter; Shortcut never invents a private replacement database.
pub trait AppSearchShortcutStore: Send + Sync {
    /// Invoked from ShortcutUser's real `android.fg` executor. The AppSearch adapter must pass
    /// ShortcutPackage's real `android.bg` executor to setSchema's work-executor parameter and
    /// complete its synchronous projection only after the `android.fg` callback fires.
    fn ensure_schema(
        &self,
        package_name: &str,
        user_id: u32,
        version: i32,
    ) -> Result<(), ShortcutError>;
    fn put(&self, shortcut: &ShortcutInfo) -> Result<(), ShortcutError>;
    fn remove(
        &self,
        package_name: &str,
        user_id: u32,
        shortcut_ids: &[String],
    ) -> Result<(), ShortcutError>;
    fn remove_all(&self, package_name: &str, user_id: u32) -> Result<(), ShortcutError>;
    fn query_ids(
        &self,
        package_name: &str,
        user_id: u32,
        shortcut_ids: &[String],
    ) -> Result<Vec<ShortcutInfo>, ShortcutError>;
    fn report_usage(
        &self,
        package_name: &str,
        user_id: u32,
        shortcut_id: &str,
    ) -> Result<(), ShortcutError>;
    fn cancel_user(&self, user_id: u32);
}

/// Mature Native graphics bridge used to scale and encode bitmap/adaptive bitmap icons.
pub trait BitmapCodec: Send + Sync {
    fn shrink_and_encode(
        &self,
        encoded_source: &[u8],
        source_width: u32,
        source_height: u32,
        max_dimension: u32,
        format: &str,
        quality: u32,
    ) -> Result<Vec<u8>, ShortcutError>;
}

/// Shared FileIntegrity bridge used after each ShortcutPackageItem AtomicFile commit. Android 14
/// treats enablement failure as diagnostic-only, but production composition must never omit the
/// attempt.
pub trait ShortcutFileIntegrity: Send + Sync {
    fn set_up_fsverity(&self, path: &Path) -> Result<(), String>;
}

/// Injected process-shared `android.fg` HandlerExecutor used by ShortcutUser AppSearch work.
pub trait ForegroundExecutor: Send + Sync {
    fn execute(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), ShortcutError>;
}

impl ForegroundExecutor for native_handler_runtime::HandlerExecutor {
    fn execute(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), ShortcutError> {
        native_handler_runtime::HandlerExecutor::execute(self, task)
            .map_err(|error| ShortcutError::Dependency(error.to_string()))
    }
}
