// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/widget/LockPatternUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless constructor handle to the original shared LockPatternUtils owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_lock_pattern_utils_constructor;

use native_application_abi::Reference;
#[cfg(target_os = "android")]
use native_handler_runtime::{runnable_abi::Runnable, CallbackFailure};
#[cfg(native_framework_libcore)]
use crate::native_lock_pattern_utils::native_lock_pattern_utils_register_tracker;
extern "C" {
    fn native_lock_pattern_utils_is_secure(owner: *const std::ffi::c_void,
        user: i32, output: *mut bool) -> *mut std::ffi::c_void;
    fn native_lock_pattern_utils_get_active_password_quality(owner: *const std::ffi::c_void,
        user: i32, output: *mut i32) -> *mut std::ffi::c_void;
    fn native_lock_pattern_utils_is_lock_screen_disabled(owner: *const std::ffi::c_void,
        user: i32, output: *mut bool) -> *mut std::ffi::c_void;
    fn native_lock_pattern_utils_get_power_button_instantly_locks(owner: *const std::ffi::c_void,
        user: i32, output: *mut bool) -> *mut std::ffi::c_void;
    fn native_lock_pattern_utils_is_separate_profile_challenge_enabled(owner: *const std::ffi::c_void,
        user: i32, output: *mut bool) -> *mut std::ffi::c_void;
    fn native_lock_pattern_utils_new(context: *const Reference, output: *mut Reference)
        -> *mut std::ffi::c_void;
    #[cfg(not(native_framework_libcore))] fn native_lock_pattern_utils_register_tracker(owner: *const std::ffi::c_void,
        tracker: *mut binder::unstable_api::AIBinder) -> *mut std::ffi::c_void;
    #[cfg(target_os = "android")]
    fn native_lock_pattern_utils_check_credential(owner: *const std::ffi::c_void,
        kind: i32, bytes: *const u8, length: usize, user: i32, progress: *const Runnable,
        source: *const Reference, response: *mut i32, timeout: *mut i32) -> *mut std::ffi::c_void;
    #[cfg(target_os = "android")]
    fn native_lock_pattern_utils_set_lockout_attempt_deadline(owner: *const std::ffi::c_void,
        user: i32, timeout_ms: i32) -> i64;
    #[cfg(target_os = "android")]
    fn native_lock_pattern_utils_get_lockout_attempt_deadline(owner: *const std::ffi::c_void, user: i32) -> i64;
}
/// Result of the original LockPatternUtils.checkCredential call.
#[cfg(target_os = "android")]
pub enum CredentialCheck {
    /// LockSettings returned RESPONSE_OK after credential verification.
    Matched,
    /// The credential check returned false.
    Rejected,
    /// GateKeeper rejected the attempt with a retry timeout in milliseconds.
    Throttled(i32),
}

/// Original LockPatternUtils, with the shared Framework constructor and service cache.
pub struct LockPatternUtils { _owner: native_application_abi::SharedReference }
impl LockPatternUtils {
    /// Stores the timeout on the existing original per-user LockPatternUtils instance.
    #[cfg(target_os = "android")]
    pub fn set_lockout_attempt_deadline(&self, user: i32, timeout_ms: i32) -> i64 {
        unsafe { native_lock_pattern_utils_set_lockout_attempt_deadline(self._owner.as_ptr(), user, timeout_ms) }
    }

    /// Returns the user's current elapsed-realtime deadline, or zero after it has expired.
    #[cfg(target_os = "android")]
    pub fn lockout_attempt_deadline(&self, user: i32) -> i64 {
        unsafe { native_lock_pattern_utils_get_lockout_attempt_deadline(self._owner.as_ptr(), user) }
    }

    /// Check on the original background executor. A progress callback is posted
    /// to the Handler captured at construction. Only the final result authorizes a match.
    #[cfg(target_os = "android")]
    pub fn check_credential(&self, kind: i32, bytes: &[u8], user: i32,
        progress: Option<(&native_handler_runtime::runnable_abi::SharedRunnable<'_>,
            &native_application_abi::SharedReference)>) -> Result<CredentialCheck, CallbackFailure> {
        let action = progress.map(|(action, _)| action.descriptor());
        let action = action.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
        let source = progress.map_or(std::ptr::null(), |(_, source)| source.as_reference());
        let mut response = 0;
        let mut timeout = 0;
        let error = unsafe { native_lock_pattern_utils_check_credential(self._owner.as_ptr(), kind, bytes.as_ptr(),
            bytes.len(), user, action, source, &mut response, &mut timeout) };
        if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        match response {
            0 => Ok(CredentialCheck::Matched),
            1 => Ok(CredentialCheck::Throttled(timeout)),
            -1 => Ok(CredentialCheck::Rejected),
            _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "invalid LockSettings credential check response"))),
        }
    }

    /// Original per-user credential quality used to select the keyguard view.
    pub fn active_password_quality(&self, user: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_lock_pattern_utils_get_active_password_quality(
            self._owner.as_ptr(), user, output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { output.assume_init() })
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Same instance's original credential query and property-invalidated cache.
    pub fn is_secure(&self, user: i32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.boolean_query(user, native_lock_pattern_utils_is_secure)
    }
    /// Original ordered secure/resource/user/demo/lock-settings query.
    pub fn is_lock_screen_disabled(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.boolean_query(user, native_lock_pattern_utils_is_lock_screen_disabled)
    }
    /// Original per-user power button lock preference.
    pub fn power_button_instantly_locks(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.boolean_query(user, native_lock_pattern_utils_get_power_button_instantly_locks)
    }
    /// Original separately secured profile predicate, including UserManager validation.
    pub fn is_separate_profile_challenge_enabled(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.boolean_query(user, native_lock_pattern_utils_is_separate_profile_challenge_enabled)
    }
    fn boolean_query(&self, user: i32, query: unsafe extern "C" fn(
        *const std::ffi::c_void, i32, *mut bool) -> *mut std::ffi::c_void)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { query(self._owner.as_ptr(), user, output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrow of this constructor-created instance for its same-platform owner implementation.
    pub fn owner_reference(&self) -> &Reference { self._owner.as_reference() }
    /// ContextImpl's original constructor argument, not a credential authority projection.
    pub fn new(context: &Reference) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_lock_pattern_utils_new(context, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self { _owner: unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) } }) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original instance method, retaining its lazy LockSettings service and original errors.
    /// `tracker` is the Binder of the same Framework StrongAuthTracker, not a state snapshot.
    pub fn register_strong_auth_tracker(&self, tracker: &binder::SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use binder::unstable_api::AsNative;
        let mut tracker = tracker.clone();
        let error = unsafe { native_lock_pattern_utils_register_tracker(
            self._owner.as_ptr(), tracker.as_native_mut()) };
        if error.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
}
