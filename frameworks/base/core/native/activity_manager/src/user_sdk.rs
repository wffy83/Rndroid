// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original ActivityManager/IActivityManager calls, on the same Framework
//! Singleton. No observer map, user cache or caller identity belongs here.
use binder::unstable_api::{new_spibinder, AIBinder};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }

fn failure(status: binder::Status) -> CallbackFailure {
    // Keep the genuine original local exception or opaque transport lease. A
    // scalar status/message is not evidence for an Android exception class.
    native_binder_failure_sdk::status_to_callback_failure(status)
}

/// # Safety
/// A nonnull binder is borrowed from this synchronous SDK invocation. Acquire
/// an independent NDK reference before adopting it; never consume the caller's.
unsafe fn borrowed_binder(raw: *mut AIBinder) -> Option<binder::SpIBinder> {
    if raw.is_null() { None } else {
        AIBinder_incStrong(raw);
        new_spibinder(raw)
    }
}
unsafe fn component_service(raw: *mut AIBinder) -> Result<
    binder::Strong<dyn super::INativeActivityManager>, CallbackFailure> {
    use binder::binder_impl::IBinderInternal;
    let mut activity = borrowed_binder(raw).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let extension = activity.get_extension().map_err(|error| failure(error.into()))?
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "ActivityManager Native component extension is missing")))?;
    extension.into_interface::<dyn super::INativeActivityManager>()
        .map_err(|error| failure(error.into()))
}

// API: M:android.app.ActivityManager#getCurrentUser()
/// Original static current-user query and Remote-only rethrow.
/// # Safety
/// output is a live writable slot borrowed only for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_sdk_current_user(output: *mut i32)
    -> *mut c_void {
    let result = super::current_user_id().map_err(|status| {
        if native_binder_death::is_remote_aidl_exception_status(&status) {
            native_binder_death::remote_exception::rethrow_from_system_server(status)
        } else { status }
    });
    match result {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(status) => failure(status).into_owned_handle(),
    }
}

// API: M:android.app.IActivityManager#registerUserSwitchObserver(android.app.IUserSwitchObserver,String)
/// Original observer registration on the caller's captured same IActivityManager.
/// # Safety
/// Nonnull binder pointers are live borrowed NDK references for this call;
/// a present name points to length valid UTF-8 bytes (the selected original TAG).
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_sdk_register_user_switch_observer(
    service: *mut AIBinder, observer: *mut AIBinder, name: *const u8,
    length: usize, present: bool) -> *mut c_void {
    let observer = borrowed_binder(observer);
    // The selected caller passes the original fixed ASCII TAG. Empty remains
    // present; null is sent unchanged to UserController's original validation.
    let name = present.then(|| std::str::from_utf8_unchecked(
        if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) }));
    let result = component_service(service).and_then(|service|
        service.registerUserSwitchObserver(observer.as_ref(), name).map_err(failure));
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(original) => original.into_owned_handle(),
    }
}

