// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Credential verification and user unlock in the original LockSettingsService.


use super::{Fields, LockSettingsService, LockSettingsUnlockDiagnostic, LockSettingsUnlockReady};
use crate::locksettings_storage::synthetic_password_crypto::Secret;
use crate::locksettings_storage::synthetic_password_manager::{CredentialUnlock, LskfCredential, SpUnlockError, SyntheticPassword};
use android_security_authorization::aidl::android::security::authorization::{
    IKeystoreAuthorization::IKeystoreAuthorization, LockScreenEvent::LockScreenEvent,
};
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_framework::{native_activity_manager_framework_client, native_log_output};
use native_framework::native_binder_death::failure::{callback_failure_to_status, status_to_callback_failure};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_locksettings_client::{CredentialCheckResult, ICheckCredentialProgressCallback, LockscreenCredential};
use native_framework::native_progress_reporter::{ProgressCallbacks, ProgressExtras, ProgressListener};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

impl LockSettingsService {
    pub(in crate::locksettings_storage) fn check_credential(self: &Arc<Self>, credential: Option<&LockscreenCredential>, user: i32,
        progress: Option<&binder::Strong<dyn ICheckCredentialProgressCallback>>,
    ) -> binder::Result<CredentialCheckResult> {
        self.context().enforce_calling_or_self_permission(
            "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsRead"))?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let Some(credential) = credential else {
            return Err(callback_failure_to_status(empty_credential()));
        };
        let result = self.verify_full_user_credential(user, credential.kind(), credential.bytes(), || {
            if let Some(progress) = progress {
                match progress.onCredentialVerified() {
                    Ok(()) => (),
                    Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                        native_log_output::warning(native_log_output::SYSTEM, "SyntheticPasswordManager",
                            &format!("progressCallback throws exception: {error}"));
                    }
                    Err(error) => return Err(SpUnlockError::Original(status_to_callback_failure(error))),
                }
            }
            Ok(())
        }).map_err(callback_failure_to_status)?;
        if credential.kind() == 3 && matches!(result, CredentialUnlock::Verified(_)) {
            use native_framework::native_trace_client::{instant, TRACE_TAG_ACTIVITY_MANAGER};
            instant(TRACE_TAG_ACTIVITY_MANAGER, Some("LockSettingsService#PIN verified"));
        }
        // The UI check only consumes the response code and retry timeout. The SP and HAT
        // remain scoped to this call; neither is returned in the native Binder reply.
        Ok(match result {
            CredentialUnlock::Rejected => CredentialCheckResult { responseCode: -1, timeoutMs: 0 },
            CredentialUnlock::Retry(ms) => CredentialCheckResult { responseCode: 1, timeoutMs: ms },
            CredentialUnlock::Verified(_) => CredentialCheckResult { responseCode: 0, timeoutMs: 0 },
        })
    }

    fn verify_full_user_credential(self: &Arc<Self>, user: i32, kind: i32, bytes: &[u8],
        matched: impl FnOnce() -> Result<(), SpUnlockError>,
    ) -> Result<CredentialUnlock, CallbackFailure> {
        let credential = match (kind, bytes) {
            (_, []) => return Err(empty_credential()),
            (1, bytes) => LskfCredential::Pattern(bytes),
            (3, bytes) => LskfCredential::Pin(bytes),
            (4, bytes) => LskfCredential::Password(bytes),
            _ => return Err(native_framework::native_throwable_sdk::illegal_argument_message(
                Some(&"Invalid lockscreen credential type".to_utf16_vec()))),
        };
        if user < 0 {
            return Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(
                "Full-user credential verification requires a concrete user")));
        }
        let fields = self.fields.get().expect("constructed LSS");
        if self.is_credential_sharable_with_parent(fields, user)? {
            return Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(
                "Profile credential unlock requires the original TrustManager and tied challenge")));
        }
        let result = {
            let manager = &fields._synthetic_passwords;
            let _guard = manager.monitor().enter();
            let key = "sp-handle".to_utf16_vec();
            let protector = self.credential_long(&key, user).map_err(|error| error.into_callback_failure())?;
            let gatekeeper = self.gatekeeper_service()
                .map_err(|error| CallbackFailure::new(LockSettingsUnlockReady(error)))?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            manager.unlock_secured_lskf(&gatekeeper, protector, user, credential, 0, matched)
                .and_then(|initial| initial.confirm(|verified| {
                    let confirmation = manager.verify_sp_challenge(&gatekeeper, user, 0, verified.password)?;
                    if !matches!(confirmation, CredentialUnlock::Verified(_)) {
                        native_log_output::error(native_log_output::SYSTEM, "LockSettingsService",
                            "verifyChallenge with SP failed after credential match");
                    }
                    Ok(confirmation)
                }))
                .map_err(SpUnlockError::into_callback_failure)?
        };
        match &result {
            CredentialUnlock::Retry(timeout_ms) if *timeout_ms > 0 => {
                const STRONG_AUTH_REQUIRED_AFTER_LOCKOUT: i32 = 0x8;
                fields._strong_auth.require_strong_auth(STRONG_AUTH_REQUIRED_AFTER_LOCKOUT, user)
                    .map_err(CallbackFailure::new)?;
            }
            CredentialUnlock::Verified(verified) => {
                self.unlock_verified_user(fields, user, &verified.password)?;
                self.on_synthetic_password_known(user, &verified.password, false)?;
            }
            _ => (),
        }
        Ok(result)
    }

    fn unlock_verified_user(&self, fields: &Fields, user: i32, password: &SyntheticPassword)
        -> Result<(), CallbackFailure> {
        unlock_keystore(user, password)?;
        let mount = fields._storage_manager.clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        self.unlock_user_key(mount, user, password, "secured")?;
        let activity = fields._activity_manager.as_ref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let completion = Arc::new(UserUnlockCompletion(CountDownLatch::one()));
        let progress = ProgressListener::new(completion.clone());
        native_activity_manager_framework_client::unlock_user_with_local_listener(activity, user, &progress)
            .map_err(status_to_callback_failure)?;
        if completion.0.await_nanos_interruptibly(15_000_000_000).is_err() {
            let interrupt = native_thread_client::Thread::current().interrupt();
            assert!(interrupt.payload.is_null(), "self interrupt is non-throwing");
        }
        Ok(())
    }
}

fn empty_credential() -> CallbackFailure {
    native_framework::native_throwable_sdk::illegal_argument_message(
        Some(&"Credential can't be null or empty".to_utf16_vec()))
}

fn unlock_keystore(user: i32, password: &SyntheticPassword) -> Result<(), CallbackFailure> {
    let password = password.derive_subkey(b"keystore-password")
        .map_err(SpUnlockError::into_callback_failure)?;
    // SyntheticPassword.deriveKeyStorePassword passes uppercase ASCII hex to Authorization.
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = Secret::new(Vec::with_capacity(password.bytes().len() * 2));
    for &byte in password.bytes() {
        encoded.extend_from_slice(&[HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
    }
    let service = native_framework::native_framework_service_manager::check_service_original(
        "android.security.authorization")?;
    let Some(service) = service else {
        native_log_output::warning(native_log_output::MAIN, "KeystoreAuthorization", "Can not connect to keystore");
        return Ok(());
    };
    let service = service.into_interface::<dyn IKeystoreAuthorization>()
        .map_err(binder::Status::from).map_err(status_to_callback_failure)?;
    // Authorization converts a missing service, RemoteException, or service-specific
    // error to a status code. LockSettings' unlockKeystore ignores that code.
    match service.onLockScreenEvent(LockScreenEvent::UNLOCK, user, Some(encoded.bytes()), None) {
        Ok(()) => Ok(()),
        Err(error) if error.exception_code() == binder::ExceptionCode::SERVICE_SPECIFIC => Ok(()),
        Err(error) if error.exception_code() == binder::ExceptionCode::NULL_POINTER
            || native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
            native_log_output::warning(native_log_output::MAIN, "KeystoreAuthorization",
                &format!("Can not connect to keystore: {error}"));
            Ok(())
        }
        Err(error) => Err(status_to_callback_failure(error)),
    }
}

struct UserUnlockCompletion(CountDownLatch);

impl ProgressCallbacks for UserUnlockCompletion {
    fn on_started(&self, _: i32) -> binder::Result<()> {
        native_log_output::debug(native_log_output::SYSTEM, "LockSettingsService", "unlockUser started");
        Ok(())
    }

    fn on_progress(&self, _: i32, progress: i32, _: &Arc<ProgressExtras>) -> binder::Result<()> {
        native_log_output::debug(native_log_output::SYSTEM, "LockSettingsService",
            &format!("unlockUser progress {progress}"));
        Ok(())
    }

    fn on_finished(&self, _: i32) -> binder::Result<()> {
        native_log_output::debug(native_log_output::SYSTEM, "LockSettingsService", "unlockUser finished");
        self.0.count_down();
        Ok(())
    }
}
