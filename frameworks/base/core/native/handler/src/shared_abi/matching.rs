// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! C bindings for original Handler query/removal semantics; no duplicated matching policy.
use super::*;

/// # Safety
/// handler is live. Query uses the original Handler identity and queue lock.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_has_pending(handler: *const c_void) -> bool {
    (*handler.cast::<Handler>()).has_messages_or_callbacks()
}

/// # Safety
/// handler is live. Query uses the original Handler identity and queue lock.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_has_messages(handler: *const c_void, what: i32, has_token: bool, token: u64) -> bool {
    (*handler.cast::<Handler>()).has_messages(what, has_token.then_some(ObjectToken(token)))
}

/// # Safety
/// handler is live. Query uses the original Handler identity and queue lock.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_has_equal_messages(handler: *const c_void, what: i32, has_key: bool, key: u64) -> bool {
    (*handler.cast::<Handler>()).has_equal_messages(what, has_key.then_some(key))
}

/// # Safety
/// handler is live. Query uses the original Handler identity and queue lock.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_has_callback(handler: *const c_void, callback: u64, has_token: bool, token: u64) -> bool {
    (*handler.cast::<Handler>()).has_callback(CallbackToken(callback), has_token.then_some(ObjectToken(token)))
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_messages(handler: *const c_void, what: i32, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match Ok(handler.remove_messages(what)) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_messages_with_token(handler: *const c_void, what: i32, has_token: bool, token: u64, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match handler.remove_messages_with_token(what, has_token.then_some(ObjectToken(token))) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_equal_messages(handler: *const c_void, what: i32, has_key: bool, key: u64, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match handler.remove_equal_messages(what, has_key.then_some(key)) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_callbacks(handler: *const c_void, callback: u64, has_token: bool, token: u64, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match Ok(handler.remove_callbacks(CallbackToken(callback), has_token.then_some(ObjectToken(token)))) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_callbacks_and_messages(handler: *const c_void, has_token: bool, token: u64, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match handler.remove_callbacks_and_messages(has_token.then_some(ObjectToken(token))) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}

/// # Safety
/// handler is live; count writable. Null count rejects before mutation; otherwise original
/// shared-null checks and lock-free payload release apply. Count is written only on success.
#[no_mangle]
pub unsafe extern "C" fn native_handler_runtime_remove_callbacks_and_equal_messages(handler: *const c_void, has_key: bool, key: u64, count: *mut usize) -> i32 {
    if count.is_null() { return -22; }
    let handler = &*handler.cast::<Handler>();
    match handler.remove_callbacks_and_equal_messages(has_key.then_some(key)) {
        Ok(removed) => { count.write(removed); 0 }
        Err(HandlerError::NullTokenOnSharedHandler) => -2,
        Err(_) => unreachable!("Handler removal only rejects shared null tokens"),
    }
}
