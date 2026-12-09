// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettingsService constructor, original LocalService and permission-checked persisted reads.
//! User lifecycle and synthetic-password unlock share the original LockSettings owner.
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::locksettings_storage::*;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverRegistrationSpec};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextNotificationManager,
    NativeContextUserManager};
use native_framework::native_handler_runtime::Handler;
use native_framework::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use once_cell::sync::OnceCell;
use std::{collections::BTreeMap, sync::{Arc, Weak}};

#[path = "credential_migration.rs"]
mod credential_migration;
#[path = "keystore_migration.rs"]
mod keystore_migration;
#[path = "credential_verification.rs"]
mod credential_verification;
#[path = "device_provisioned_observer.rs"]
mod device_provisioned_observer;
use device_provisioned_observer::DeviceProvisionedObserver;

/// Preserves each actual construction error without substituting success/default state.
#[derive(Debug)]
pub enum LockSettingsConstructionError {
    /// Original RKS failure, including its typed non-std-error cleanup/KeyStore payloads.
    Recoverable(RecoverableManagerError),
    /// ServiceThread creation failure.
    Thread(std::io::Error),
    /// Original StrongAuth construction/registration failure.
    StrongAuth(StrongAuthError),
    /// Existing ActivityThread registered-receiver error boundary.
    Receiver(native_framework::native_activity_thread_runtime::ContextReceiverError),
    /// Original LockSettingsStorage construction failure.
    Storage(native_framework::native_sqlite_runtime_client::DatabaseError),
    /// Actual Context service lookup failure.
    Context(binder::Status),
    /// Original Framework ServiceManager lookup failure.
    Mount(native_framework::native_framework_service_manager::BinderFailure),
    /// Original escrow construction dependency failure.
    Escrow(crate::locksettings_storage::RebootEscrowConstructionError),
    /// Original LocalServices duplicate-registration exception, after dependency construction.
    LocalService(native_framework::native_lock_settings_internal::DuplicateService),
}

// No producer for password metrics has been admitted at this construction entry.
enum PasswordMetrics {}

/// Original LSS instance; the LocalService uses this same state, not a separate authority.
pub struct LockSettingsService {
    _monitor: Monitor,
    _separate_challenge_lock: Monitor,
    _provisioned_observer: DeviceProvisionedObserver,
    pub(in crate::locksettings_storage) user_creation_removal: crate::locksettings_storage::local_service::UserCreationRemoval,
    _headless_auth_secret_lock: Monitor,
    _user_password_metrics: BTreeMap<i32, PasswordMetrics>,
    pub(in crate::locksettings_storage) has_secure_lock_screen: std::sync::atomic::AtomicBool,
    pub(in crate::locksettings_storage) gatekeeper: std::sync::Mutex<Option<Arc<crate::locksettings_storage::system_ready::GateKeeperConnection>>>,
    pub(in crate::locksettings_storage) auth_secret: std::sync::Mutex<Option<binder::SpIBinder>>,
    // One original object's fields become available after its constructor. This is not a
    // service registry or readiness flag, and cannot be read as a completed lifecycle.
    fields: OnceCell<Fields>,
}
struct Fields {
    _injector: LockSettingsInjector,
    _context: NativeApplicationContext,
    lock_settings_settings: native_framework::native_content_settings_client::NativeLockSettingsSettingsClient,
    _key_store: Arc<native_framework::native_android_keystore_client::AndroidKeyStore>,
    _recoverable_key_store: Arc<RecoverableKeyStoreManager>,
    _handler: Handler,
    _strong_auth: LockSettingsStrongAuth,
    _activity_manager: Option<binder::SpIBinder>,
    _receiver: Option<NativeRegisteredReceiver>,
    _storage: Arc<LockSettingsStorage>,
    _notification_manager: Option<NativeContextNotificationManager>,
    _user_manager: Option<NativeContextUserManager>,
    _storage_manager: Option<binder::SpIBinder>,
    _strong_auth_tracker: SynchronizedStrongAuthTracker,
    _gatekeeper_passwords: BTreeMap<i64, Vec<u8>>,
    _synthetic_passwords: Arc<SyntheticPasswordManager>,
    _managed_password_cache: ManagedProfilePasswordCache,
    _biometric_queue: BiometricDeferredQueue,
    _reboot_escrow: RebootEscrowManager,
    user_manager_cache: std::sync::Mutex<BTreeMap<i32, Option<Arc<NativeContextUserManager>>>>,
    // AuthSecret/GateKeeper/AuthSecret HAL fields remain null until their real accessors run.
}

struct EscrowCallbacks { _owner: Weak<LockSettingsService> }
impl RebootEscrowCallbacks for EscrowCallbacks {}

impl LockSettingsService {
    pub(in crate::locksettings_storage) fn get_strong_auth_for_user(&self, user: i32) -> binder::Result<i32> {
        self.context().enforce_calling_or_self_permission(
            "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsRead"))?;
        Ok(self.fields.get().expect("constructed LSS")._strong_auth_tracker.strong_auth_for_user(user))
    }

    pub(in crate::locksettings_storage) fn user_present(&self, user: i32) -> binder::Result<()> {
        self.context().enforce_calling_or_self_permission(
            "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsWrite"))?;
        self.fields.get().expect("constructed LSS")._strong_auth.require_strong_auth(0, user)
            .map_err(|error| match error {
                crate::locksettings_storage::strong_auth::StrongAuthError::InvalidUser => binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT, Some(&error.to_string())),
                other => native_framework::native_binder_death::failure::callback_failure_with_status(
                    CallbackFailure::new(other), binder::Status::from(binder::StatusCode::UNKNOWN_TRANSACTION)),
            })
    }

    pub(in crate::locksettings_storage) fn set_reboot_escrow_listener(&self,
        listener: Arc<dyn native_framework::native_lock_settings_internal::RebootEscrowListener>) {
        self.fields.get().expect("LSS constructor completed before original phase500")
            ._reboot_escrow.set_reboot_escrow_listener(listener);
    }
}

#[derive(Debug)]
struct LockSettingsUnlockDiagnostic(&'static str);
impl std::fmt::Display for LockSettingsUnlockDiagnostic {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(self.0)
    }
}
impl std::error::Error for LockSettingsUnlockDiagnostic {}

#[derive(Debug)]
struct LockSettingsUnlockReady(crate::locksettings_storage::LockSettingsReadyError);
impl std::fmt::Display for LockSettingsUnlockReady {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.0, output)
    }
}
impl std::error::Error for LockSettingsUnlockReady {}

// Original anonymous inner BroadcastReceiver retains its outer service. ActivityThread owns
// the registered callback; dropping a caller's construction reference must not silently turn
// an accepted broadcast into a no-op. No second Handler or receiver registry is introduced.
struct LockSettingsReceiver { owner: Arc<LockSettingsService> }
impl NativeBroadcastReceiver for LockSettingsReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        match delivery.intent.action.as_deref() {
            Some("android.intent.action.USER_STARTING") => self.owner
                .on_user_starting_broadcast(&delivery.owner_payload)
                .map_err(|error| format!("LockSettings USER_STARTING: {error:?}").into()),
            // PLAN permits non-replaying registration without admitting all future branches.
            // These are NOT implemented Android errors or successful operations. A real
            // delivery exposes the pending owner path through the existing callback failure
            // boundary and invalidates diagnostic progress beyond that point.
            Some("android.intent.action.USER_ADDED") =>
                Err("LockSettings USER_ADDED: AndroidKeyStoreMaintenance path not implemented".into()),
            Some("android.intent.action.LOCALE_CHANGED") =>
                Err("LockSettings LOCALE_CHANGED: encryption notification path not implemented".into()),
            _ => Ok(()), // Original receiver ignores actions outside its three branches.
        }
    }
}

/// Retain storage failures separately from the current owner-payload decoding boundary.
#[derive(Debug)]
pub(in crate::locksettings_storage) enum LockSettingsUserStartingError {
    Payload(String),
    ConstructorNotComplete,
    Storage(native_framework::native_sqlite_runtime_client::DatabaseError),
    Context(binder::Status),
    Pending(&'static str),
}

impl LockSettingsUserStartingError {
    /// The synchronous SystemService callback retains real Context/Binder failures for
    /// SSM's catch(Exception). Pending and legacy producers are not Android Throwables.
    pub(in crate::locksettings_storage) fn into_lifecycle_failure(self) -> crate::native_system_service::SystemServicePhaseFailure {
        use crate::native_system_service::SystemServicePhaseFailure;
        match self {
            Self::Context(status) => SystemServicePhaseFailure::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)),
            error => SystemServicePhaseFailure::Diagnostic(format!("LSS onStartUser: {error:?}")),
        }
    }
}

impl LockSettingsService {
    /// Original Binder entry: permission check precedes queuing MSG_REGISTER_TRACKER.
    /// Registration/callback replay remains on the existing LockSettingsStrongAuth Handler.
    pub(in crate::locksettings_storage) fn set_strong_auth_tracker(&self,
        tracker: native_framework::native_lock_pattern_utils::StrongAuthTrackerCallback,
        register: bool) -> binder::Result<()> {
        self.context().enforce_calling_or_self_permission(
            "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsRead"))?;
        let strong_auth = &self.fields.get().expect("constructed LSS")._strong_auth;
        let result = if register { strong_auth.register_tracker(tracker) }
            else { strong_auth.unregister_tracker(tracker) };
        result
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_with_status(
                CallbackFailure::new(error), binder::Status::from(binder::StatusCode::UNKNOWN_TRANSACTION)))
    }
    /// Original LockSettingsService.unlockUserKeyIfUnsecured. This LocalService call is
    /// opportunistic: a checked Storage RemoteException is logged by LSS; UserController
    /// separately rechecks the live key state before progressing to RunningUnlocking.
    pub(in crate::locksettings_storage) fn unlock_user_key_if_unsecured(self: &Arc<Self>, user: i32)
        -> Result<(), CallbackFailure> {
        let fields = self.fields.get().ok_or_else(|| CallbackFailure::new(
            LockSettingsUnlockDiagnostic("LSS constructor has not completed")))?;
        let spm = &fields._synthetic_passwords;
        let _sp_guard = spm.monitor().enter();
        let mount = fields._storage_manager.clone().ok_or_else(||
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("LockSettingsService mStorageManager is null"))))?;
        let is_unlocked = native_framework::native_storage_listener_client::query_user_key_unlocked(mount.clone(), user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if is_unlocked {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                &format!("CE storage for user {user} is already unlocked"));
            return Ok(());
        }
        let key: Vec<u16> = "sp-handle".to_utf16_vec();
        let value = fields._storage.get_string(Some(&key), None, user)
            .map_err(CallbackFailure::new)?;
        let protector = match value.as_deref() {
            None | Some([]) => 0,
            Some(value) => native_decimal_parse::i64_from_utf16(value).ok_or_else(||
                CallbackFailure::new(LockSettingsUnlockDiagnostic(
                    "LockSettingsStorage.getLong(sp-handle) NumberFormatException")))?,
        };
        if spm.credential_type(protector, user)
            .map_err(crate::locksettings_storage::synthetic_password_manager::SpUnlockError::into_callback_failure)? != -1 {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                &format!("Not unlocking CE storage for secured user {user} yet"));
            return Ok(());
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
            &format!("Unwrapping synthetic password for unsecured user {user}"));
        // Original argument evaluation: getGateKeeperService precedes protector-id lookup in
        // unlockLskfBasedProtector. The no-handle path need not transact with GateKeeper.
        let gatekeeper = self.gatekeeper_service().map_err(|error|
            CallbackFailure::new(LockSettingsUnlockReady(error)))?;
        let sp = spm.unlock_lskf_none(gatekeeper.as_ref(), protector, user).map_err(CallbackFailure::new)?;
        self.on_synthetic_password_known(user, &sp, false)?;
        self.unlock_user_key(mount, user, &sp, "unsecured")
    }

    fn unlock_user_key(&self, mount: binder::SpIBinder, user: i32,
        sp: &crate::locksettings_storage::synthetic_password_manager::SyntheticPassword, user_type: &str)
        -> Result<(), CallbackFailure> {
        let fields = self.fields.get().expect("constructed LSS");
        // Check live CE state again before deriving the key or calling vold.
        if native_framework::native_storage_listener_client::query_user_key_unlocked(mount.clone(), user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? { return Ok(()); }
        let user_info = fields._user_manager.as_ref().ok_or_else(||
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("LockSettingsService mUserManager is null"))))?
            .user_info(user).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("UserManager.getUserInfo returned null"))))?;
        let secret = sp.derive_subkey(b"fbe-key").map_err(CallbackFailure::new)?;
        match native_framework::native_storage_listener_client::unlock_user_key(
            mount, user, user_info.serialNumber, secret.bytes()) {
            Ok(()) => {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    &format!("Unlocked CE storage for {user_type} user {user}"));
                Ok(())
            },
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    &format!("Failed to unlock CE storage for {user_type} user {user}: {error}"));
                Ok(())
            },
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    fn on_synthetic_password_known(&self, user: i32,
        sp: &crate::locksettings_storage::synthetic_password_manager::SyntheticPassword, just_created: bool)
        -> Result<(), CallbackFailure> {
        let fields = self.fields.get().expect("constructed LSS");
        if native_framework::native_system_properties::get_int("ro.gsid.image_running", 0)
            .map_err(CallbackFailure::new)? > 0 {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                "Running in GSI; skipping calls to AuthSecret and RebootEscrow");
            return Ok(());
        }
        fields._reboot_escrow.call_to_reboot_escrow_if_needed(user, sp.version, sp.raw())
            .map_err(|error| CallbackFailure::new(LockSettingsUnlockDiagnostic(error)))?;
        let auth_secret = self.auth_secret.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone();
        let Some(auth_secret) = auth_secret else { return Ok(()); };
        let headless = native_framework::native_user_manager::is_headless_system_user_mode()
            .map_err(|error| match error {
                native_framework::native_user_manager::ModeError::Framework(status)
                | native_framework::native_user_manager::ModeError::DeadSystem(status)
                | native_framework::native_user_manager::ModeError::RemoteFromSystemServer(status) =>
                    native_framework::native_binder_death::failure::status_to_callback_failure(status),
            })?;
        if headless {
            // Headless mode's permanent-admin/full-user and persisted vendor-secret branches
            // are not this reference product's no-password system-user path.
            let operation = if just_created { "AuthSecret headless user creation" }
                else { "AuthSecret headless user unlock" };
            return Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(operation)));
        }
        if user != 0 { return Ok(()); }
        let secret = sp.derive_subkey(b"authsecret-hal").map_err(CallbackFailure::new)?;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
            &format!("Sending vendor auth secret to IAuthSecret HAL as user: {user}"));
        let descriptor: Vec<u16> = "android.hardware.authsecret.IAuthSecret".to_utf16_vec();
        let mut copied = secret.bytes().to_vec();
        let result = native_framework::native_binder_death::proxy::transact_with_descriptor(&auth_secret,
            &descriptor, binder::binder_impl::FIRST_CALL_TRANSACTION,
            binder::binder_impl::FLAG_ONEWAY, false,
            |mut parcel| parcel.write(&copied));
        for byte in &mut copied { unsafe { std::ptr::write_volatile(byte, 0); } }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        match result {
            Ok(_) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    &format!("Failed to send vendor auth secret to IAuthSecret HAL: {error}"));
                Ok(())
            },
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }
    /// Lifecycle.onUserStarting is separate from the USER_STARTING receiver's DB prefetch.
    /// Preserve the original manager query and predicate before touching the storage key.
    pub(in crate::locksettings_storage) fn on_start_user(&self, user_id: i32) -> Result<(), LockSettingsUserStartingError> {
        use LockSettingsUserStartingError as Error;
        let fields = self.fields.get().ok_or(Error::ConstructorNotComplete)?;
        let users = fields._user_manager.as_ref().ok_or_else(|| Error::Context(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("LockSettingsService mUserManager is null"))))?;
        let user = users.user_info(user_id).map_err(Error::Context)?.ok_or_else(|| Error::Context(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("UserManager.getUserInfo returned null"))))?;
        // UserInfo.isManagedProfile delegates to UserManager.isUserTypeManagedProfile;
        // neither user 0 nor the legacy FLAG_MANAGED_PROFILE substitutes for this query.
        if user.userType != "android.os.usertype.profile.MANAGED" {
            return Ok(());
        }
        let mount = fields._storage_manager.clone().ok_or_else(|| Error::Context(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("LockSettingsService mStorageManager is null"))))?;
        let unlocked = match native_framework::native_storage_listener_client::query_user_key_unlocked(mount, user_id) {
            Ok(value) => value,
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    &format!("failed to check user key locked state: {error}"));
                false
            }
            Err(error) => return Err(Error::Context(error)),
        };
        if unlocked { return Ok(()); }
        // The next original call is isUserSecure/getCredentialTypeInternal, before parent,
        // quiet-mode or notification queries. Do not guess a credential or notify outcome.
        Err(Error::Pending("managed-profile encryption notification credential query"))
    }

    /// Original onUnlockUser posts a Runnable to the constructor's LSS ServiceThread
    /// Handler; it does not execute notification or profile-lock work on AMS's caller.
    pub(in crate::locksettings_storage) fn on_unlock_user(self: &Arc<Self>, user_id: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields.get().ok_or_else(|| CallbackFailure::new(
            LockSettingsUnlockDiagnostic("LSS onUnlockUser before constructor completion")))?;
        let owner = self.clone();
        let posted = native_framework::native_handler_runtime::HandlerExecutor::new(&fields._handler)
            .execute_fallible(move || owner.handle_unlock_user(user_id));
        match posted {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_unlock_user(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields.get().expect("posted constructed LSS");
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
            "LockSettingsService", &format!("Hiding encryption notification for user {user_id}"));
        // SystemMessage.NOTE_FBE_ENCRYPTED_NOTIFICATION, system_messages.proto API-34.
        fields._notification_manager.as_ref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .cancel_as_user(None, 9, user_id)?;
        if !self.is_credential_sharable_with_parent(fields, user_id)? { return Ok(()); }
        // The positive branch constructs LockscreenCredential.createNone
        // before tying the profile's lock to its parent.
        Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(
            "LSS onUnlockUser tieProfileLockIfNecessary/createNone is not paired")))
    }

    fn is_credential_sharable_with_parent(&self, fields: &Fields, user_id: i32)
        -> Result<bool, CallbackFailure> {
        let cached = fields.user_manager_cache.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).get(&user_id).cloned();
        let manager = match cached {
            Some(manager) => manager,
            None => {
                // The original exact "system" Context branch cannot throw NameNotFound.
                // Keep other actual failures, and do not hold the cache borrow over lookup.
                let context = fields._context.create_package_context_as_user("system", 0, user_id)?
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let manager = context.user_manager()
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                    .map(Arc::new);
                let old = fields.user_manager_cache.lock().unwrap_or_else(
                    std::sync::PoisonError::into_inner).insert(user_id, manager.clone());
                drop(old);
                manager
            }
        };
        manager.as_ref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .is_credential_sharable_with_parent()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    /// Original Lifecycle phase-550 pair: FRP migration first, then escrow loading. The
    /// diagnostic product has FRP disabled; if enabled, do not turn the missing persistent
    /// block/SP migration into a fabricated success.
    pub(in crate::locksettings_storage) fn phase_activity_manager_ready(&self) -> Result<(), crate::locksettings_storage::LockSettingsReadyError> {
        if native_framework::native_lock_pattern_utils::frp_credential_enabled(self.context())
            .map_err(crate::locksettings_storage::LockSettingsReadyError::Resources)? {
            let migrated = self.storage().get_boolean(
                Some(&"migrated_frp2".to_utf16_vec()), false, 0)
                .map_err(crate::locksettings_storage::LockSettingsReadyError::Storage)?;
            if !migrated {
                let quality = self.storage().get_string(
                    Some(&"lockscreen.password_type".to_utf16_vec()),
                    None, 0).map_err(crate::locksettings_storage::LockSettingsReadyError::Storage)?;
                if quality.is_some() {
                    return Err(crate::locksettings_storage::LockSettingsReadyError::Pending(
                        "FRP secure credential migration"));
                }
                let key: Vec<u16> = "migrated_frp2".to_utf16_vec();
                let value: Vec<u16> = "true".to_utf16_vec();
                self.storage().write_key_value(Some(&key), Some(&value), 0)
                    .map_err(crate::locksettings_storage::LockSettingsReadyError::Storage)?;
            }
        }
        self.fields.get().expect("constructed LSS")
            ._reboot_escrow.load_reboot_escrow_data_if_available()
    }

    pub(in crate::locksettings_storage) fn biometric_queue_system_ready(&self) -> Result<(), crate::locksettings_storage::LockSettingsReadyError> {
        let fields = self.fields.get().expect("constructed LSS");
        let fingerprint = fields._injector.fingerprint_manager()
            .map_err(crate::locksettings_storage::LockSettingsReadyError::Biometric)?;
        let face = fields._injector.face_manager().map_err(crate::locksettings_storage::LockSettingsReadyError::Biometric)?;
        let biometric = fields._injector.biometric_manager().map_err(crate::locksettings_storage::LockSettingsReadyError::Context)?;
        fields._biometric_queue.system_ready(fingerprint, face, biometric);
        Ok(())
    }
    pub(in crate::locksettings_storage) fn provisioning_observer_system_ready(self: &Arc<Self>)
        -> Result<(), crate::locksettings_storage::LockSettingsReadyError> {
        self._provisioned_observer.on_system_ready(self,
            &self.fields.get().expect("constructed LSS").lock_settings_settings)
    }
    pub(in crate::locksettings_storage) fn monitor(&self) -> &Monitor { &self._monitor }
    /// Original getBoolean: permission first, then the same versioned storage/cache.
    pub(in crate::locksettings_storage) fn get_boolean(&self, key: Option<&[u16]>, default: bool, user: i32)
        -> Result<bool, native_framework::native_locksettings_client::LockSettingsQueryError> {
        use native_framework::native_locksettings_client::LockSettingsQueryError as Error;
        self.check_database_read_permission(key, user).map_err(Error::Framework)?;
        self.storage().get_boolean(key, default, user)
            .map_err(|error| Error::Original(error.into_callback_failure()))
    }
    /// Original getCredentialType: password-have permission before the SP monitor/read.
    pub(in crate::locksettings_storage) fn get_credential_type(&self, user: i32)
        -> Result<i32, native_framework::native_locksettings_client::LockSettingsQueryError> {
        use native_framework::native_locksettings_client::LockSettingsQueryError as Error;
        const PERMISSION: &str = "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE";
        if self.context().check_calling_or_self_permission(PERMISSION)
            .map_err(Error::Framework)? != 0 {
            use native_framework::native_event_log_client::EventItem;
            native_framework::native_event_log_client::write_event_array(0x534e4554, Some(&[
                EventItem::String("28251513"),
                EventItem::Int32(binder::ThreadState::get_calling_uid() as i32),
                EventItem::String(""),
            ]));
        }
        self.context().enforce_calling_or_self_permission(PERMISSION,
            Some("LockSettingsHave")).map_err(Error::Framework)?;
        if user == -9999 {
            // This is the original FRP credential branch, not the boot/current-user read.
            // PersistentDataBlock/FRP decoding must be paired before it can return a type.
            return Err(Error::Original(CallbackFailure::new(LockSettingsUnlockDiagnostic(
                "LockSettingsService.getFrpCredentialType is not yet paired"))));
        }
        let fields = self.fields.get().ok_or_else(|| Error::Original(CallbackFailure::new(
            LockSettingsUnlockDiagnostic("LSS constructor has not completed"))))?;
        let manager = &fields._synthetic_passwords;
        let _guard = manager.monitor().enter();
        // getCurrentLskfBasedProtectorId calls the permission-checked public getLong.
        let key: Vec<u16> = "sp-handle".to_utf16_vec();
        self.check_database_read_permission(Some(&key), user).map_err(Error::Framework)?;
        let protector = self.credential_long(&key, user)?;
        if protector == 0 { return Ok(-1); }
        let credential = manager.credential_type(protector, user)
            .map_err(|error| Error::Original(error.into_callback_failure()))?;
        if credential != 2 { return Ok(credential); }
        // Only the old combined PASSWORD_OR_PIN format consults the stored quality.
        let quality_key: Vec<u16> = "lockscreen.password_type".to_utf16_vec();
        // getKeyguardStoredQuality calls mStorage directly after the public permission check;
        // unlike getCurrentLskfBasedProtectorId, it does not re-enter public getLong.
        let quality = self.credential_long(&quality_key, user)? as i32;
        if quality >= 0x40000 { return Ok(4); }
        if quality == 0x20000 || quality == 0x30000 { return Ok(3); }
        Err(Error::Original(native_framework::native_throwable_sdk::illegal_argument_message(
            Some(&format!("Quality is neither Pin nor password: {quality}")
                .to_utf16_vec()))))
    }

    fn credential_long(&self, key: &[u16], user: i32)
        -> Result<i64, native_framework::native_locksettings_client::LockSettingsQueryError> {
        use native_framework::native_locksettings_client::LockSettingsQueryError as Error;
        let value = self.storage().get_string(Some(key), None, user)
            .map_err(|error| Error::Original(error.into_callback_failure()))?;
        let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(0); };
        native_decimal_parse::i64_from_utf16(&value).ok_or_else(|| {
            let mut message: Vec<u16> = "For input string: \"".to_utf16_vec();
            message.extend_from_slice(&value);
            message.push(u16::from(b'"'));
            Error::Original(native_framework::native_throwable_sdk::number_format_message(Some(&message)))
        })
    }

    /// Original LSS read: permission first, then the existing separate-challenge monitor.
    pub(in crate::locksettings_storage) fn get_separate_profile_challenge_enabled(&self, user: i32)
        -> Result<bool, native_framework::native_locksettings_client::LockSettingsQueryError> {
        use native_framework::native_locksettings_client::LockSettingsQueryError;
        let key: Vec<u16> = "lockscreen.profilechallenge".to_utf16_vec();
        self.check_database_read_permission(Some(&key), user)
            .map_err(LockSettingsQueryError::Framework)?;
        let _guard = self._separate_challenge_lock.enter();
        self.storage().get_boolean(Some(&key), false, user)
            .map_err(|error| LockSettingsQueryError::Original(error.into_callback_failure()))
    }
    pub(in crate::locksettings_storage) fn context(&self) -> &NativeApplicationContext {
        &self.fields.get().expect("constructed LSS")._context
    }
    /// Original database-read permission check, before FRP/null/default/storage handling.
    /// No identity clear, user substitution, extra lock or Handler dispatch.
    pub(in crate::locksettings_storage) fn check_database_read_permission(&self, key: Option<&[u16]>, user: i32)
        -> binder::Result<()> {
        const PERMISSION: &str = "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE";
        if self.fields.get().expect("constructed LSS")._context
            .check_calling_or_self_permission(PERMISSION)? != 0 {
            let uid = binder::ThreadState::get_calling_uid();
            let mut message = format!("uid={uid} needs permission {PERMISSION} to read ").into_bytes();
            // C-string carrier only: libbinder Status::writeToParcel uses libutils's
            // String16 UTF-8 decoder, which restores each unit including C0 80/NUL and
            // surrogate triples. Do not use Rust's lossy UTF-16 conversion for the key.
            if let Some(key) = key {
                for &unit in key {
                    if unit != 0 && unit < 128 { message.push(unit as u8); }
                    else if unit < 2048 {
                        message.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 63) as u8]);
                    } else {
                        message.extend([0xe0 | (unit >> 12) as u8,
                            0x80 | ((unit >> 6) & 63) as u8, 0x80 | (unit & 63) as u8]);
                    }
                }
            } else { message.extend_from_slice(b"null"); }
            message.extend_from_slice(format!(" for user {user}").as_bytes());
            let message = std::ffi::CString::new(message).expect("nonzero C-string carrier");
            return Err(binder::Status::new_exception(binder::ExceptionCode::SECURITY, Some(&message)));
        }
        Ok(())
    }

    pub(in crate::locksettings_storage) fn storage(&self) -> &LockSettingsStorage {
        &self.fields.get().expect("constructed LSS")._storage
    }

    /// Original mBroadcastReceiver's USER_STARTING branch. Invoked by the LSS receiver on
    /// the existing main Looper, not by the constructor or systemReady.
    pub(in crate::locksettings_storage) fn on_user_starting_broadcast(&self, payload: &[u8])
        -> Result<(), LockSettingsUserStartingError> {
        #[cfg(native_services_image)]
        use crate::native_activity_manager_user_broadcast_payload;
        use native_activity_manager_user_broadcast_payload::{
            decode_user_start_broadcast_user_handle, ACTION_USER_STARTING,
        };
        let user = decode_user_start_broadcast_user_handle(ACTION_USER_STARTING, payload, 0)
            .map_err(LockSettingsUserStartingError::Payload)?;
        self.fields.get().ok_or(LockSettingsUserStartingError::ConstructorNotComplete)?
            ._storage.prefetch_user(user).map_err(LockSettingsUserStartingError::Storage)
    }

    /// Original constructor through LocalService publication. This is not Lifecycle.onStart.
    /// # Safety
    /// Must run at the original LSS/main-thread point with the actual Context, its Settings
    /// attachment and ActivityThread. Until Binder/lifecycle are implemented, the host
    /// may only use this at the explicitly authorized recovery diagnostic boundary and stop
    /// before systemReady/480. USER_ADDED/LOCALE_CHANGED remain explicit unimplemented paths;
    /// a diagnostic that reaches either cannot count it as successful delivery.
    /// The LocalService exposes the actual early User operations, not empty credential APIs.
    pub unsafe fn construct(context: NativeApplicationContext,
        settings: &native_framework::native_content_settings_client::NativeRecoverableKeyStoreSettingsClient,
        lock_settings_settings: native_framework::native_content_settings_client::NativeLockSettingsSettingsClient,
        activity_thread: &NativeSystemActivityThread)
        -> Result<Arc<Self>, LockSettingsConstructionError> {
        let owner = Arc::new(Self {
            _monitor: Monitor::new(), _separate_challenge_lock: Monitor::new(),
            _provisioned_observer: DeviceProvisionedObserver::default(),
            user_creation_removal: crate::locksettings_storage::local_service::UserCreationRemoval::new(),
            _headless_auth_secret_lock: Monitor::new(),
            _user_password_metrics: BTreeMap::new(),
            has_secure_lock_screen: std::sync::atomic::AtomicBool::new(false),
            gatekeeper: std::sync::Mutex::new(None), auth_secret: std::sync::Mutex::new(None),
            fields: OnceCell::new(),
        });
        // Original inner receiver is a field initializer, before the constructor body.
        let receiver = Box::new(LockSettingsReceiver { owner: owner.clone() });
        let mut injector = LockSettingsInjector::new(context.clone());
        let key_store = Arc::new(injector.java_key_store());
        let recoverable_key_store = injector.recoverable_key_store(settings)
            .map_err(LockSettingsConstructionError::Recoverable)?;
        let handler = injector.handler().map_err(LockSettingsConstructionError::Thread)?;
        let strong_auth = injector.strong_auth().map_err(LockSettingsConstructionError::StrongAuth)?;
        let activity_manager = injector.activity_manager().map_err(LockSettingsConstructionError::Context)?;
        let mut filter = native_framework::native_intent::IntentFilter::default();
        for action in ["android.intent.action.USER_ADDED", "android.intent.action.USER_STARTING",
            "android.intent.action.LOCALE_CHANGED"] { filter.add_action(action); }
        let (receiver, _sticky) = activity_thread.register_receiver(
            Some(receiver), ReceiverRegistrationSpec {
                filter, package_name: context.package_name(), feature_id: None, receiver_id: None,
                required_permission: None, user_id: -1, flags: 0,
            }).map_err(LockSettingsConstructionError::Receiver)?;
        // Original ignores the returned sticky Intent. Delivery still belongs to the original
        // main-Looper ReceiverDispatcher; no callback replay, alternate executor or new Handler.
        let storage = Arc::new(injector.storage().map_err(LockSettingsConstructionError::Storage)?);
        let notification_manager = injector.notification_manager().map_err(LockSettingsConstructionError::Context)?;
        let user_manager = injector.user_manager().map_err(LockSettingsConstructionError::Context)?;
        let storage_manager = injector.storage_manager().map_err(LockSettingsConstructionError::Mount)?;
        let strong_auth_tracker = injector.strong_auth_tracker().map_err(LockSettingsConstructionError::StrongAuth)?;
        strong_auth_tracker.register(&strong_auth).map_err(LockSettingsConstructionError::StrongAuth)?;
        let gatekeeper_passwords = BTreeMap::new();
        let synthetic_passwords = Arc::new(injector.synthetic_password_manager(storage.clone())
            .map_err(LockSettingsConstructionError::Context)?);
        let managed_password_cache = injector.managed_profile_password_cache(key_store.clone());
        let biometric_queue = BiometricDeferredQueue::new(synthetic_passwords.clone(), handler.clone());
        let reboot_escrow = injector.reboot_escrow_manager(
            Arc::new(EscrowCallbacks { _owner: Arc::downgrade(&owner) }), storage.clone())
            .map_err(LockSettingsConstructionError::Escrow)?;
        let fields = Fields { _injector: injector, _context: context, _key_store: key_store,
            _recoverable_key_store: recoverable_key_store, _handler: handler, _strong_auth: strong_auth,
            lock_settings_settings,
            _activity_manager: activity_manager, _receiver: receiver, _storage: storage,
            _notification_manager: notification_manager, _user_manager: user_manager,
            _storage_manager: storage_manager, _strong_auth_tracker: strong_auth_tracker,
            _gatekeeper_passwords: gatekeeper_passwords, _synthetic_passwords: synthetic_passwords,
            _managed_password_cache: managed_password_cache, _biometric_queue: biometric_queue,
            _reboot_escrow: reboot_escrow, user_manager_cache: std::sync::Mutex::new(BTreeMap::new()) };
        if owner.fields.set(fields).is_err() { unreachable!("one original LSS construction"); }
        crate::locksettings_storage::local_service::publish(&owner).map_err(LockSettingsConstructionError::LocalService)?;
        Ok(owner)
    }
}
