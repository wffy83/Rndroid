// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original systemReady ordering through restored provisioning, cache invalidation and prefetch.
//! Later work remains
//! explicit; callers must not treat an unfinished path as lock-settings readiness.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::locksettings_storage::LockSettingsService;
use binder::SpIBinder;
use native_framework::native_binder_death::{BinderDeathRecipient, BinderFailure, DeathLinkError};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Original producer errors remain typed; Pending is an implementation boundary, not an
/// Android failure or a successful fallback. No phase-480 completion may consume it as success.
#[derive(Debug)]
pub enum LockSettingsReadyError {
    /// Original Context/Package/permission error.
    Context(binder::Status),
    /// Original SQLite object/cause, without reducing it to a string or missing value.
    Storage(native_framework::native_sqlite_runtime_client::DatabaseError),
    /// Original shared Framework ServiceManager exception/catch result.
    ServiceManager(BinderFailure),
    /// A non-RemoteException death-link failure, which the original getter does not catch.
    DeathLink(DeathLinkError),
    /// Existing Context Resources error boundary.
    Resources(String),
    /// Existing shared Settings client failure, not an unprovisioned/default result.
    Settings(String),
    /// Original first SystemProperties exception, retained through shared invalidation.
    Cache(native_framework::native_lock_pattern_utils::CacheInvalidationError),
    /// Original Framework lookup failure or explicit pending non-null manager constructor.
    Biometric(native_framework::native_context_impl::NativeBiometricConstructionError),
    /// Actual failure from a boot callback with a Framework-owned cause.
    Original(native_framework::native_handler_runtime::CallbackFailure),
    /// An original control-flow branch whose implementation is not yet closed.
    Pending(&'static str),
}

pub(in crate::locksettings_storage) struct GateKeeperConnection {
    binder: SpIBinder,
    // Holds the Rust view of the same original recipient retained by BinderProxy's link.
    // Callback backedges are weak, not a new registration list or a reference-count cycle.
    _recipient: Arc<BinderDeathRecipient>,
}

impl LockSettingsService {
    /// Original getGateKeeperService synchronized on this LSS, not a second cache owner.
    pub(in crate::locksettings_storage) fn gatekeeper_service(self: &Arc<Self>) -> Result<Option<SpIBinder>, LockSettingsReadyError> {
        let _monitor = self.monitor().enter();
        if let Some(connection) = lock(&self.gatekeeper).as_ref() {
            return Ok(Some(connection.binder.clone()));
        }
        let service = native_framework::native_framework_service_manager::get_service(
            "android.service.gatekeeper.IGateKeeperService")
            .map_err(LockSettingsReadyError::ServiceManager)?;
        let service = match service {
            Some(service) => service,
            None => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    "Unable to acquire GateKeeperService");
                return Ok(None);
            }
        };
        let owner = Arc::downgrade(self);
        let recipient = Arc::new_cyclic(|recipient: &std::sync::Weak<BinderDeathRecipient>| {
            let recipient = recipient.clone();
            BinderDeathRecipient::new(move |_| {
                let owner = owner.upgrade().ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("LockSettingsService released")))?;
                let recipient = recipient.upgrade().ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("GateKeeper death recipient released")))?;
                // Java's callback is NOT synchronized(this). The small Rust reference mutex
                // is never held across unlink/callback/destruction. Use mGateKeeperService,
                // not the callback's 'who', and unlink this exact recipient before clearing.
                let connection = lock(&owner.gatekeeper).clone().ok_or_else(||
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("GateKeeperService is null during death notification")))?;
                recipient.unlink(&connection.binder)?;
                let old = lock(&owner.gatekeeper).take();
                drop(old);
                Ok(())
            })
        });
        if let Err(error) = recipient.link(&service) {
            if !error.is_remote_failure() { return Err(LockSettingsReadyError::DeathLink(error)); }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                &format!(" Unable to register death recipient: {error}"));
            // Original catch continues and assigns even after a RemoteException from link.
        }
        *lock(&self.gatekeeper) = Some(Arc::new(GateKeeperConnection {
            binder: service.clone(), _recipient: recipient,
        }));
        Ok(Some(service))
    }

    fn acquire_auth_secret(&self) -> Result<(), LockSettingsReadyError> {
        let service = native_framework::native_framework_service_manager::wait_for_declared_service(
            "android.hardware.authsecret.IAuthSecret/default")
            .map_err(LockSettingsReadyError::ServiceManager)?;
        let present = service.is_some();
        let old = std::mem::replace(&mut *lock(&self.auth_secret), service);
        drop(old);
        if present {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
                "Device implements AIDL AuthSecret HAL");
            Ok(())
        } else {
            // The reference product declares the AIDL instance. Do not turn a future HIDL
            // branch into an invented 'no HAL' result or expand it before it is required.
            Err(LockSettingsReadyError::Pending("AuthSecret HIDL lookup/adapter"))
        }
    }

    pub(in crate::locksettings_storage) fn report_device_setup_complete(self: &Arc<Self>)
        -> Result<(), LockSettingsReadyError> {
        use binder::binder_impl::{FIRST_CALL_TRANSACTION, FLAG_CLEAR_BUF};
        use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
        let gatekeeper = self.gatekeeper_service()?.ok_or_else(|| LockSettingsReadyError::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let descriptor = "android.service.gatekeeper.IGateKeeperService".to_utf16_vec();
        let result = proxy::transact_with_descriptor(&gatekeeper, &descriptor,
            FIRST_CALL_TRANSACTION + 5, FLAG_CLEAR_BUF, true, |_| Ok(())).and_then(|reply| {
                if !reply.handled { return Err(binder::StatusCode::UNKNOWN_TRANSACTION.into()); }
                let reply = reply.parcel.ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
                proxy::read_native_aidl_exception(reply.borrowed_ref())
            });
        match result {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM, "LockSettingsService",
                    &format!("Failure reporting to IGateKeeperService: {error}"));
                Ok(())
            }
            Err(error) => Err(LockSettingsReadyError::Original(status_to_callback_failure(error))),
        }
    }

    /// Original systemReady entry; no caller may advance 480 after Pending. Only the ordering
    /// follows the recovery path; non-null Fingerprint/Face construction still returns Pending.
    pub fn system_ready(self: &Arc<Self>) -> Result<(), LockSettingsReadyError> {
        const PERMISSION: &str = "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE";
        if self.context().check_calling_or_self_permission(PERMISSION)
            .map_err(LockSettingsReadyError::Context)? != 0 {
            native_framework::native_log_output::security_event("28251513",
                binder::ThreadState::get_calling_uid() as i32, "");
        }
        self.context().enforce_calling_or_self_permission(PERMISSION, Some("LockSettingsWrite"))
            .map_err(LockSettingsReadyError::Context)?;
        let package = self.context().package_manager().map_err(LockSettingsReadyError::Context)?
            .ok_or_else(|| LockSettingsReadyError::Context(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null"))))?;
        self.has_secure_lock_screen.store(package.has_system_feature(
            Some("android.software.secure_lock_screen"), 0).map_err(LockSettingsReadyError::Context)?,
            std::sync::atomic::Ordering::Relaxed);
        self.migrate_old_key_namespaces().map_err(LockSettingsReadyError::Original)?;
        self.gatekeeper_service()?;
        self.acquire_auth_secret()?;
        self.provisioning_observer_system_ready()?;
        native_framework::native_lock_pattern_utils::invalidate_credential_type_cache()
            .map_err(LockSettingsReadyError::Cache)?;
        self.storage().prefetch_user(0).map_err(LockSettingsReadyError::Storage)?;
        self.biometric_queue_system_ready()
    }
}
