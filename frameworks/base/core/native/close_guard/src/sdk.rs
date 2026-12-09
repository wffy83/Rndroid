// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/CloseGuard.java
// Copyright (C) 2019 The Android Open Source Project

//! Only the original android.util.CloseGuard public Android API crosses C here.
use crate::native_android_util_close_guard::{CloseGuard, Error, ReportFailure};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
fn error(error: Error) -> CallbackFailure {
    match error {
        Error::NullCloser => native_throwable_sdk::null_pointer_message(Some(
            &"closer == null".encode_utf16().collect::<Vec<_>>(),
        )),
        Error::NullReporter => native_throwable_sdk::null_pointer_message(Some(
            &"reporter == null".encode_utf16().collect::<Vec<_>>(),
        )),
        Error::Capture(-12) => native_throwable_sdk::out_of_memory_failure(),
        original @ Error::Capture(_) => CallbackFailure::new(original),
    }
}
fn report_error(error: ReportFailure) -> CallbackFailure {
    let original = error.callback_failure();
    if original.is_null() {
        CallbackFailure::new(error)
    } else {
        unsafe { CallbackFailure::from_borrowed_handle(original) }
    }
}
fn result(value: Result<(), Error>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), |original| {
        error(original).into_owned_handle()
    })
}
fn null_receiver() -> *mut c_void {
    native_throwable_sdk::null_pointer_message(None).into_owned_handle()
}
// API: C:android.util.CloseGuard#<init>()
#[no_mangle]
pub extern "C" fn native_android_util_close_guard_create() -> *const c_void {
    Arc::into_raw(Arc::new(CloseGuard::new())).cast()
}
/// # Safety
/// guard is a live owned CloseGuard handle. The retained lease is independent.
// API: C:android.util.CloseGuard#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_android_util_close_guard_retain(guard: *const c_void) {
    if !guard.is_null() {
        Arc::increment_strong_count(guard.cast::<CloseGuard>());
    }
}
/// # Safety
/// guard is null or transfers one owned CloseGuard handle; no resource is closed by release.
// API: C:android.util.CloseGuard#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_android_util_close_guard_release(guard: *const c_void) {
    if !guard.is_null() {
        drop(Arc::from_raw(guard.cast::<CloseGuard>()));
    }
}
/// # Safety
/// guard is null or live; when present, method points to length readable UTF-16 units.
/// The name is synchronously borrowed and the original Core owner retains its own copy.
// API: M:android.util.CloseGuard#open(String)
#[no_mangle]
pub unsafe extern "C" fn native_android_util_close_guard_open(
    guard: *const c_void,
    method: *const u16,
    length: usize,
    present: bool,
) -> *mut c_void {
    let Some(guard) = guard.cast::<CloseGuard>().as_ref() else {
        return null_receiver();
    };
    let method = if !present {
        None
    } else if length == 0 {
        Some(&[][..])
    } else {
        Some(std::slice::from_raw_parts(method, length))
    };
    result(guard.open(method))
}
/// # Safety
/// guard is null or a live borrowed SDK handle.
// API: M:android.util.CloseGuard#close()
#[no_mangle]
pub unsafe extern "C" fn native_android_util_close_guard_close(
    guard: *const c_void,
) -> *mut c_void {
    let Some(guard) = guard.cast::<CloseGuard>().as_ref() else {
        return null_receiver();
    };
    guard.close();
    std::ptr::null_mut()
}
/// # Safety
/// guard is null or a live borrowed SDK handle. Returned error transfers the same producer
/// failure to the existing Handler SDK release contract; warning never closes this guard.
// API: M:android.util.CloseGuard#warnIfOpen()
#[no_mangle]
pub unsafe extern "C" fn native_android_util_close_guard_warn_if_open(
    guard: *const c_void,
) -> *mut c_void {
    let Some(guard) = guard.cast::<CloseGuard>().as_ref() else {
        return null_receiver();
    };
    guard
        .warn_if_open()
        .err()
        .map_or(std::ptr::null_mut(), |error| {
            report_error(error).into_owned_handle()
        })
}
