// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! HandlerThread/Handler Android API projections; run/getLooper state stays in this owner.
use super::{CallbackFailure, HandlerThread};
use std::{ffi::c_void, io};

fn io_failure(error: io::Error) -> *mut c_void {
    // HandlerThread.construct/start_constructed already put their actual producer failure in
    // io::Error. Only that known original carrier is unwrapped; no class or status is inferred.
    let failure = error.get_ref().and_then(|value| value.downcast_ref::<CallbackFailure>())
        .cloned().unwrap_or_else(|| CallbackFailure::new(error));
    failure.into_owned_handle()
}
/// Original HandlerThread(String,int), without Thread.start or queue publication.
///
/// # Safety
/// Nullable UTF-16 name and writable output are borrowed synchronously; success transfers one object.
// API: C:android.os.HandlerThread#<init>(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_construct(name: *const u16, length: usize,
    priority: i32, output: *mut *const c_void) -> *mut c_void {
    let name = if name.is_null() { None } else { Some(std::slice::from_raw_parts(name, length)) };
    match HandlerThread::construct_utf16(name, priority) {
        Ok(thread) => { *output = Box::into_raw(Box::new(thread)).cast(); std::ptr::null_mut() }
        Err(error) => io_failure(error),
    }
}
const _: native_handler_runtime::HandlerThreadConstructor = native_handler_thread_sdk_construct;
/// Releases the original constructed object without implicit quit, retry, join or field reset.
///
/// # Safety
/// Thread is one owned constructor result, released exactly once after API users stop borrowing.
// API: C:android.os.HandlerThread#<init>(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_release(thread: *const c_void) {
    drop(Box::from_raw(thread.cast_mut().cast::<HandlerThread>()));
}
/// Original Thread.start on the already-constructed HandlerThread.
///
/// # Safety
/// The same constructed object stays live for the whole call; failure does not consume it.
// API: M:java.lang.Thread#start()
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_start(thread: *const c_void) -> *mut c_void {
    (*thread.cast::<HandlerThread>()).start_constructed().err()
        .map_or(std::ptr::null_mut(), io_failure)
}
/// Original getLooper wait/null result, with no extra queue/TLS or priority implementation.
///
/// # Safety
/// Thread stays live throughout the original wait. Non-null result is one owned queue handle.
// API: M:android.os.HandlerThread#getLooper()
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_get_looper(thread: *const c_void) -> *const c_void {
    (*thread.cast::<HandlerThread>()).looper_queue().map_or(std::ptr::null(), |queue|
        queue.into_owned_native_handle())
}
/// Original getThreadId, including -1 before run and after normal Looper exit.
///
/// # Safety
/// Thread is a live original API object during the call.
// API: M:android.os.HandlerThread#getThreadId()
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_get_thread_id(thread: *const c_void) -> i32 {
    (*thread.cast::<HandlerThread>()).thread_id()
}

/// Original cached getThreadHandler, not a fresh Handler per SDK getter.
/// # Safety
/// Thread is live and output writable during the synchronous call. Success
/// transfers one handler lease; failure transfers the same owned Throwable.
// API: M:android.os.HandlerThread#getThreadHandler()
#[no_mangle]
pub unsafe extern "C" fn native_handler_thread_sdk_get_thread_handler(thread: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    match (*thread.cast::<HandlerThread>()).thread_handler() {
        Ok(handler) => {
            // This original internal Thread holds the shared Runtime's client
            // view, so transfer its actual owned handle, never wrap that client
            // layout as though it were the Runtime's Arc<Handler> allocation.
            *output = handler.into_owned_native_handle();
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}
