// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/KeyEvent.java
// Copyright (C) 2006 The Android Open Source Project

//! KeyEvent APP capabilities retain the original Framework allocation.

use super::{InputEvent, KeyEvent};
use native_application_abi::{Reference, ReferenceClass};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

// API: C:android.view.KeyEvent#<init>(long,long,int,int,int,int,int,int,int,int)
unsafe extern "C" fn retain(event: *const c_void) {
    Arc::increment_strong_count(event.cast::<KeyEvent>());
}

// API: C:android.view.KeyEvent#<init>(long,long,int,int,int,int,int,int,int,int)
unsafe extern "C" fn release(event: *const c_void) {
    drop(Arc::from_raw(event.cast::<KeyEvent>()));
}

/// Retains the same event for an original application callback.
/// The callback may keep its own reference after event dispatch returns.
pub fn callback_reference(event: &KeyEvent) -> Reference {
    let data = std::ptr::from_ref(event);
    // All KeyEvent constructors allocate an Arc. This borrow is backed by
    // the live dispatcher (or other original owner) when the count is raised.
    unsafe {
        Arc::increment_strong_count(data);
        Reference::from_class_parts(data.cast(), retain, release, ReferenceClass::KEY_EVENT)
    }
}

/// Borrow the KeyEvent held by a Framework-issued SDK reference.
///
/// # Safety
/// The reference must be the original read-only capability loan issued by Framework.
pub unsafe fn key_event_from_reference(value: &Reference) -> Result<&KeyEvent, CallbackFailure> {
    if value.as_ptr().is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    if !value.has_class(ReferenceClass::KEY_EVENT) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast::<KeyEvent>())
}

// API: C:android.view.KeyEvent#<init>(long,long,int,int,int,int,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_key_event_sdk_new(down_time: i64, event_time: i64, action: i32,
    code: i32, repeat: i32, meta_state: i32, device_id: i32, scan_code: i32, flags: i32,
    source: i32, output: *mut Reference) {
    let event = KeyEvent::new(down_time, event_time, action, code, repeat, meta_state,
        device_id, scan_code, flags, source);
    output.write(callback_reference(&event));
}

// API: M:android.view.KeyEvent#setDisplayId(int)
#[no_mangle]
pub unsafe extern "C" fn native_key_event_sdk_set_display_id(event: *const Reference, display: i32)
    -> *mut c_void {
    let result = event.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|value| key_event_from_reference(value))
        .map(|event| event.set_display_id(display));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Reads the original KeyEvent passed to dispatch on the caller's UI thread.
/// # Safety
/// Event borrows an actual KeyEvent; both output slots remain writable.
// API: M:android.view.KeyEvent#getAction(), M:android.view.KeyEvent#getKeyCode()
#[no_mangle]
pub unsafe extern "C" fn native_key_event_sdk_get_action_and_code(event: *const c_void,
    action: *mut i32, code: *mut i32) -> *mut c_void {
    let Some(event) = event.cast::<KeyEvent>().as_ref() else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    action.write(event.action());
    code.write(event.key_code());
    ptr::null_mut()
}
/// Reads the modifiers of the actual KeyEvent delivered to a View.
/// # Safety
/// The caller lends a live KeyEvent and writable output for this synchronous call.
// API: M:android.view.KeyEvent#getMetaState()
#[no_mangle]
pub unsafe extern "C" fn native_key_event_sdk_get_meta_state(event: *const c_void,
    output: *mut i32) -> *mut c_void {
    let Some(event) = event.cast::<KeyEvent>().as_ref() else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    output.write(event.meta_state());
    ptr::null_mut()
}
// API: M:android.view.KeyEvent#normalizeMetaState(int)
#[no_mangle]
pub extern "C" fn native_key_event_sdk_normalize_meta_state(state: i32) -> i32 {
    super::KeyEvent::normalize_meta_state(state)
}
