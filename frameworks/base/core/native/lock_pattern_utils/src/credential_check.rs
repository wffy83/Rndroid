// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LockPatternUtils.checkCredential and its original one-shot Handler callback.

#[cfg(native_framework_libcore)]
use crate::native_locksettings_client;
use super::LockPatternUtils;
use binder::{BinderFeatures, Interface, Strong};
use native_application_abi::{Reference, SharedReference};
use native_binder_death::failure::status_to_callback_failure;
use native_handler_runtime::{runnable_abi::{Runnable, SharedRunnable}, CallbackFailure, CallbackToken, Handler, Looper};
use native_locksettings_client::{BnCheckCredentialProgressCallback, CredentialCheckResult,
    ICheckCredentialProgressCallback, LockscreenCredential};
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Mutex};

struct EarlyMatch {
    handler: Handler,
    action: SharedReference,
    run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    token: u64,
    source: SharedReference,
}

struct WrappedCallback(Mutex<Option<EarlyMatch>>);

impl Interface for WrappedCallback {}

impl ICheckCredentialProgressCallback for WrappedCallback {
    fn onCredentialVerified(&self) -> binder::Result<()> {
        let event = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(event) = event {
            // The stub drops its captures after post. The original Handler message
            // retains the accepted Runnable and Application until dispatch/recycle.
            let action = unsafe { SharedRunnable::from_owned(event.action,
                CallbackToken::from_raw(event.token), event.run, &[]) };
            event.handler.post_shared(&action, &event.source)
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
        }
        Ok(())
    }
}

impl LockPatternUtils {
    fn check_credential(&self, kind: i32, bytes: &[u8], user: i32, progress: Option<(&Runnable, &Reference)>)
        -> Result<CredentialCheckResult, CallbackFailure> {
        if Looper::main_queue().is_some_and(|queue| queue.is_current_thread()) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"should not be called from the main thread.".to_utf16_vec())));
        }
        let service = self.lock_settings()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let progress: Option<Strong<dyn ICheckCredentialProgressCallback>> = if let Some((action, source)) = progress {
            let handler = self._handler.clone().ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                &"Must construct LockPatternUtils on a looper thread to use progress callbacks.".to_utf16_vec())))?;
            // The SDK passes a resident Runnable and its complete Application
            // root. The Binder callback only transports them to the Handler.
            let event = EarlyMatch {
                handler, run: action.run, token: action.callback_token,
                action: unsafe { SharedReference::from_owned(action.instance.clone()) },
                source: unsafe { SharedReference::from_owned(source.clone()) },
            };
            Some(BnCheckCredentialProgressCallback::new_binder(WrappedCallback(Mutex::new(Some(event))),
                BinderFeatures::default()))
        } else {
            None
        };
        let request = LockscreenCredential::new(kind, bytes.to_vec());
        match service.check_credential(&request, user, progress.as_ref()) {
            Ok(result) => Ok(result),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                let failure = status_to_callback_failure(error);
                let original = native_throwable_sdk::borrowed_readout(&failure).ok_or_else(|| failure.clone())?;
                unsafe { crate::native_log_output::write_exception_utf16(0, 6, &"LockPatternUtils".to_utf16_vec(),
                    &"failed to check credential".to_utf16_vec(), original) }
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(CredentialCheckResult { responseCode: -1, timeoutMs: 0 })
            }
            Err(error) => Err(status_to_callback_failure(error)),
        }
    }
}

/// Calls the same Framework LockPatternUtils instance from its worker.
/// # Safety
/// Owner is live, bytes are readable throughout the call, and the optional
/// callback retains a Send Runnable and its full enclosing Application.
/// The response and timeout slots are read only on success.
// API: M:com.android.internal.widget.LockPatternUtils#checkCredential(com.android.internal.widget.LockscreenCredential,int,com.android.internal.widget.LockPatternUtils.CheckCredentialProgressCallback)
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_check_credential(owner: *const c_void,
    kind: i32, bytes: *const u8, length: usize, user: i32, progress: *const Runnable,
    source: *const Reference, response: *mut i32, timeout: *mut i32) -> *mut c_void {
    let owner = &*owner.cast::<LockPatternUtils>();
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
    let progress = progress.as_ref().zip(source.as_ref());
    match owner.check_credential(kind, bytes, user, progress) {
        Ok(value) => {
            response.write(value.responseCode);
            timeout.write(value.timeoutMs);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// Owner is a live constructor-issued LockPatternUtils retained through the call.
// API: M:com.android.internal.widget.LockPatternUtils#setLockoutAttemptDeadline(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_set_lockout_attempt_deadline(owner: *const c_void,
    user: i32, timeout_ms: i32) -> i64 {
    let deadline = (native_handler_runtime::elapsed_realtime_millis() as i64).wrapping_add(i64::from(timeout_ms));
    if user != -9999 { // USER_FRP uses the lower layer's own deadline.
        let owner = &*owner.cast::<LockPatternUtils>();
        owner.lockout_deadlines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(user, deadline);
    }
    deadline
}

/// # Safety
/// Owner is a live constructor-issued LockPatternUtils retained through the call.
// API: M:com.android.internal.widget.LockPatternUtils#getLockoutAttemptDeadline(int)
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_get_lockout_attempt_deadline(owner: *const c_void,
    user: i32) -> i64 {
    let owner = &*owner.cast::<LockPatternUtils>();
    let mut deadlines = owner.lockout_deadlines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let deadline = deadlines.get(&user).copied().unwrap_or(0);
    if deadline != 0 && deadline < native_handler_runtime::elapsed_realtime_millis() as i64 {
        deadlines.remove(&user);
        0
    } else {
        deadline
    }
}
