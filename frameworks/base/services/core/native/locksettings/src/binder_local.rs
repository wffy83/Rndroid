// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Binder.attachInterface for this LSS, not a second registry or Lifecycle shortcut.
use crate::locksettings_storage::{LockSettingsReadyError, LockSettingsService};
use native_framework::native_locksettings_client::{Complete, DESCRIPTOR, LockSettingsTable, ReadyErrorRef, Text};
use native_framework::native_locksettings_client::{CredentialCheckResult, ICheckCredentialProgressCallback, LockscreenCredential};
use native_framework::native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

unsafe extern "C" fn describe(error: *const c_void, callback: Text, output: *mut c_void) {
    let message = format!("{:?}", &*error.cast::<LockSettingsReadyError>());
    callback(output, message.as_ptr(), message.len());
}
unsafe extern "C" fn release_error(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<LockSettingsReadyError>()));
}
// Project only actual immutable producer objects and their existing lifetime operations.
// Scalar Binder fields, String diagnostics and Native Pending do not establish a Throwable.
fn original_failure(error: &LockSettingsReadyError) -> Option<CallbackFailure> {
    use native_framework::native_binder_death::proxy::uncaught_exception;
    let failure = match error {
        LockSettingsReadyError::Context(status) |
        LockSettingsReadyError::Biometric(
            native_framework::native_context_impl::NativeBiometricConstructionError::Framework(status)) => {
            unsafe { CallbackFailure::from_uncaught(uncaught_exception(status)?) }
        }
        LockSettingsReadyError::Storage(error) => error.original_failure()?,
        LockSettingsReadyError::Biometric(
            native_framework::native_context_impl::NativeBiometricConstructionError::Original(original)) =>
            original.clone(),
        LockSettingsReadyError::Cache(error) => error.clone().into_failure(),
        _ => return None,
    };
    // SQLite's retained Context failure may still be an opaque Native diagnostic. Keep
    // that original owner error unless its real Throwable readout/printer is available.
    let original = failure.uncaught()?;
    let available = !original.readout.context.is_null() && original.print_stack.is_some();
    unsafe { original.error.destroy.expect("original failure lease release")(original.error.payload); }
    available.then_some(failure)
}
unsafe extern "C" fn ready(owner: *mut c_void, complete: Complete, output: *mut c_void) {
    let owner = &*owner.cast::<Arc<LockSettingsService>>();
    let error = match owner.system_ready() {
        Ok(()) => ReadyErrorRef { object: std::ptr::null_mut(), pending: false,
            describe: None, release: None, original_failure: std::ptr::null_mut() },
        Err(error) => {
            let pending = matches!(&error, LockSettingsReadyError::Pending(_) |
                LockSettingsReadyError::Biometric(
                    native_framework::native_context_impl::NativeBiometricConstructionError::Pending(_)));
            let original_failure = original_failure(&error)
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle);
            ReadyErrorRef { object: Box::into_raw(Box::new(error)).cast(), pending,
                describe: Some(describe), release: Some(release_error), original_failure }
        }
    };
    complete(output, error);
}
unsafe extern "C" fn release_owner(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<Arc<LockSettingsService>>()));
}
unsafe fn set_tracker(owner: *mut c_void, tracker: &binder::SpIBinder, register: bool)
    -> binder::Result<()> {
    let owner = &*owner.cast::<Arc<LockSettingsService>>();
    let tracker = native_framework::native_lock_pattern_utils::StrongAuthTrackerCallback::from_registered_binder(tracker.clone());
    owner.set_strong_auth_tracker(tracker, register)
}
static TABLE: LockSettingsTable = LockSettingsTable {
    system_ready: ready, set_strong_auth_tracker: set_tracker,
    get_separate_profile_challenge_enabled: separate_profile_challenge,
    get_credential_type: credential_type,
    get_boolean: read_boolean,
    check_credential,
    get_strong_auth_for_user,
    user_present,
};
unsafe fn get_strong_auth_for_user(owner: *mut c_void, user: i32) -> binder::Result<i32> {
    (*owner.cast::<Arc<LockSettingsService>>()).get_strong_auth_for_user(user)
}
unsafe fn user_present(owner: *mut c_void, user: i32) -> binder::Result<()> {
    (*owner.cast::<Arc<LockSettingsService>>()).user_present(user)
}
unsafe fn check_credential(owner: *mut c_void, credential: Option<&LockscreenCredential>, user: i32,
    progress: Option<&binder::Strong<dyn ICheckCredentialProgressCallback>>) -> binder::Result<CredentialCheckResult> {
    (*owner.cast::<Arc<LockSettingsService>>()).check_credential(credential, user, progress)
}
unsafe fn read_boolean(owner: *mut c_void, key: Option<&[u16]>, default: bool, user: i32)
    -> Result<bool, native_framework::native_locksettings_client::LockSettingsQueryError> {
    (*owner.cast::<Arc<LockSettingsService>>()).get_boolean(key, default, user)
}
unsafe fn credential_type(owner: *mut c_void, user: i32)
    -> Result<i32, native_framework::native_locksettings_client::LockSettingsQueryError> {
    (*owner.cast::<Arc<LockSettingsService>>()).get_credential_type(user)
}
unsafe fn separate_profile_challenge(owner: *mut c_void, user: i32)
    -> Result<bool, native_framework::native_locksettings_client::LockSettingsQueryError> {
    (*owner.cast::<Arc<LockSettingsService>>()).get_separate_profile_challenge_enabled(user)
}
pub(in crate::locksettings_storage) fn attach(binder: &binder::SpIBinder, owner: &Arc<LockSettingsService>) -> bool {
    // The retained owner does not retain its Binder, avoiding a Binder/attachment RC cycle.
    unsafe { native_framework::native_framework_binder_client::attach_interface(binder, DESCRIPTOR,
        Box::into_raw(Box::new(owner.clone())).cast(),
        (&TABLE as *const LockSettingsTable).cast(), release_owner) }
}
