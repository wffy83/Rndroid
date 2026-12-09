// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LSS's original Lifecycle.onStart: construct once, then publish that same authority.
//! Publication does not establish readiness; SystemServer resolves the original Binder separately.
use crate::locksettings_storage::LockSettingsService;
use binder::{BinderFeatures, Interface, Status, StatusCode};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_content_settings_client::NativeRecoverableKeyStoreSettingsClient;
use native_framework::native_locksettings_client::{BnNativeLockSettings, INativeLockSettings};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser, PHASE_ACTIVITY_MANAGER_READY};
use std::sync::Arc;

/// Original SystemService entrypoints; construction is deferred until onStart.
pub struct LockSettingsLifecycle {
    activity_thread: Arc<NativeSystemActivityThread>,
    settings: NativeRecoverableKeyStoreSettingsClient,
    lock_settings_settings: native_framework::native_content_settings_client::NativeLockSettingsSettingsClient,
    owner: once_cell::sync::OnceCell<Arc<LockSettingsService>>,
}
impl LockSettingsLifecycle {
    /// # Safety
    /// Start only at the original main-thread LSS construction point, with live system
    /// Context/Settings. Publication does not authorize a later boot phase.
    pub unsafe fn new(activity_thread: Arc<NativeSystemActivityThread>,
        settings: NativeRecoverableKeyStoreSettingsClient,
        lock_settings_settings: native_framework::native_content_settings_client::NativeLockSettingsSettingsClient) -> Self {
        Self { activity_thread, settings, lock_settings_settings, owner: once_cell::sync::OnceCell::new() }
    }

    /// Original local boot callback after AMS returns from systemReady.
    /// Uses the authority constructed and published by this Lifecycle's onStart.
    pub fn on_third_party_apps_started(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let owner = self.owner.get().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        owner.user_creation_removal.on_third_party_apps_started(owner)
    }
}
impl SystemService for LockSettingsLifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.locksettings.LockSettingsService$Lifecycle"
    }
    fn on_start(&self) -> Result<(), String> {
        // AndroidKeyStoreProvider.install is JCA provider registration, not a new Android
        // service. Native consumers already bind the original shared KeyStore owner directly.
        let owner = unsafe { LockSettingsService::construct(
            self.activity_thread.application_context(), &self.settings,
            self.lock_settings_settings.clone(), &self.activity_thread)
        }.map_err(|error| format!("LockSettings construction failed: {error:?}"))?;
        self.owner.set(owner.clone()).map_err(|_| "LSS Lifecycle already started".to_owned())?;
        let service = BnNativeLockSettings::new_binder(LockSettingsBinder { owner: owner.clone() },
            BinderFeatures::default());
        let binder = service.as_binder();
        if !crate::locksettings_storage::binder_local::attach(&binder, &owner) {
            return Err("LSS Stub unexpectedly has a remote Binder".to_owned());
        }
        binder::add_service("lock_settings", binder)
            .map_err(|error| format!("LockSettings Binder publication failed: {error}"))
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            let owner = self.owner.get().ok_or_else(||
                "LSS phase 550 reached before Lifecycle onStart".to_owned())?;
            return owner.phase_activity_manager_ready()
                .map_err(|error| format!("LSS phase 550: {error:?}"));
        }
        Ok(())
    }
    // Registration does not replay these callbacks. Explicit pending paths are not Android
    // errors or successful delivery; reaching one invalidates progress beyond this diagnostic.
    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_starting_typed(user).map_err(|failure| match failure {
            SystemServicePhaseFailure::Diagnostic(message) => message,
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
        })
    }
    fn on_user_starting_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.get().ok_or_else(|| SystemServicePhaseFailure::Diagnostic(
            "LSS onStartUser before Lifecycle onStart".to_owned()))?
            .on_start_user(user.user_id() as i32)
            .map_err(crate::locksettings_storage::service::LockSettingsUserStartingError::into_lifecycle_failure)
    }
    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocking_typed(user).map_err(|failure| match failure {
            SystemServicePhaseFailure::Diagnostic(message) => message,
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
        })
    }
    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.get().ok_or_else(|| SystemServicePhaseFailure::Diagnostic(
            "LSS onUnlockUser before Lifecycle onStart".to_owned()))?
            .on_unlock_user(user.user_id() as i32)
            .map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_stopped(&self, _: &TargetUser) -> Result<(), String> {
        Err("LSS onCleanupUser not implemented".into())
    }
}

struct LockSettingsBinder { owner: Arc<LockSettingsService> }
impl Interface for LockSettingsBinder {}
impl INativeLockSettings for LockSettingsBinder {
    fn getStrongAuthForUser(&self, user: i32) -> binder::Result<i32> {
        self.owner.get_strong_auth_for_user(user)
    }
    fn userPresent(&self, user: i32) -> binder::Result<()> {
        self.owner.user_present(user)
    }

    fn checkCredential(&self,
        credential: Option<&native_framework::native_locksettings_client::LockscreenCredential>, user: i32,
        progress: Option<&binder::Strong<dyn native_framework::native_locksettings_client::ICheckCredentialProgressCallback>>,
    ) -> binder::Result<native_framework::native_locksettings_client::CredentialCheckResult> {
        self.owner.check_credential(credential, user, progress)
    }

    fn getCredentialType(&self, user: i32) -> binder::Result<i32> {
        self.owner.get_credential_type(user)
            .map_err(native_framework::native_locksettings_client::LockSettingsQueryError::into_status)
    }
    fn getSeparateProfileChallengeEnabled(&self, user: i32) -> binder::Result<bool> {
        self.owner.get_separate_profile_challenge_enabled(user)
            .map_err(native_framework::native_locksettings_client::LockSettingsQueryError::into_status)
    }
    fn registerStrongAuthTracker(&self, tracker: &binder::Strong<dyn
        native_strong_auth_tracker_aidl::aidl::android::app::trust::IStrongAuthTracker::IStrongAuthTracker>)
        -> binder::Result<()> {
        self.owner.set_strong_auth_tracker(unsafe {
            native_framework::native_lock_pattern_utils::StrongAuthTrackerCallback::from_registered_binder(
                tracker.as_binder())
        }, true)
    }
    fn unregisterStrongAuthTracker(&self, tracker: &binder::Strong<dyn
        native_strong_auth_tracker_aidl::aidl::android::app::trust::IStrongAuthTracker::IStrongAuthTracker>)
        -> binder::Result<()> {
        self.owner.set_strong_auth_tracker(unsafe {
            native_framework::native_lock_pattern_utils::StrongAuthTrackerCallback::from_registered_binder(
                tracker.as_binder())
        }, false)
    }
    fn getString(&self, key: Option<&[u16]>, default: Option<&[u16]>, user: i32)
        -> binder::Result<Option<Vec<u16>>> {
        self.owner.check_database_read_permission(key, user)?;
        self.owner.storage().get_string(key, default, user).map_err(database_transaction_error)
    }
    fn getBoolean(&self, key: Option<&[u16]>, default: bool, user: i32)
        -> binder::Result<bool> {
        self.owner.get_boolean(key, default, user)
            .map_err(native_framework::native_locksettings_client::LockSettingsQueryError::into_status)
    }
}

fn database_transaction_error(error: native_framework::native_sqlite_runtime_client::DatabaseError) -> Status {
    if error.is_illegal_argument() {
        return Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some(error.message()));
    }
    // Parcel.writeException cannot serialize SQLException; JavaBBinder reports the uncaught
    // exception and returns UNKNOWN_TRANSACTION. Never relabel it as permission denial, a
    // service-specific exception, or a missing value. Complete Throwable logging/local-call
    // propagation remains pending; this diagnostic does not certify that failure boundary.
    native_framework::native_log_output::error(native_framework::native_log_output::MAIN, "JavaBinder", &format!(
        "*** Uncaught remote exception! Exceptions are not yet supported across processes. Client PID {} UID {}. {error}",
        binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid()));
    Status::from(StatusCode::UNKNOWN_TRANSACTION)
}
