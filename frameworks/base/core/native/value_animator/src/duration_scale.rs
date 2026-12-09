// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! ValueAnimator's original process-wide weak DurationScaleChangeListener list.
use super::duration_abi::ScaleCallback;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};
struct Listener(ScaleCallback);
static LISTENERS: Mutex<Vec<Weak<Listener>>> = Mutex::new(Vec::new());
unsafe extern "C" fn retain(pointer: *const c_void) { Arc::increment_strong_count(pointer.cast::<Listener>()); }
unsafe extern "C" fn release(pointer: *const c_void) { drop(Arc::from_raw(pointer.cast::<Listener>())); }

/// Allocates only the callback identity; registration and ValueAnimator initialization are separate.
/// # Safety
/// callback is live, thread-safe, and its changed function returns an owned Runtime failure or null.
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_scale_listener_new(callback: *const ScaleCallback) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(Listener((*callback).clone()))).cast(), retain, release) }
}
fn matches(entry: &Weak<Listener>, listener: *const c_void) -> bool {
    // A non-null input is strongly retained by this call's borrower. Identity comparison
    // therefore needs no upgrade: dropping a temporary last Arc inside LISTENERS could run
    // the foreign callback's cleanup under this Rust mutex and deadlock on reentry.
    if listener.is_null() { entry.strong_count() == 0 }
    else { entry.as_ptr().cast::<c_void>() == listener }
}
/// Preserves first vacant slot, duplicate identity, weak retention, and original null behavior.
/// # Safety
/// listener is null or a retained identity returned by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_scale_listener_register(listener: *const c_void) -> bool {
    let _ = super::duration_scale();
    let mut entries = LISTENERS.lock().unwrap_or_else(|error| error.into_inner());
    let mut vacant = None;
    for (index, entry) in entries.iter().enumerate() {
        if entry.strong_count() == 0 {
            if vacant.is_none() { vacant = Some(index); }
        } else if matches(entry, listener) { return false; }
    }
    let weak = if listener.is_null() { Weak::new() } else {
        Arc::increment_strong_count(listener.cast::<Listener>());
        Arc::downgrade(&Arc::from_raw(listener.cast::<Listener>()))
    };
    if let Some(index) = vacant { entries[index] = weak; } else { entries.push(weak); }
    true
}
/// Removes the first matching weak entry; null selects the first cleared/null entry.
/// # Safety
/// listener is null or a retained identity returned by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_scale_listener_unregister(listener: *const c_void) -> bool {
    let _ = super::duration_scale();
    let mut entries = LISTENERS.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(index) = entries.iter().position(|entry| matches(entry, listener)) {
        entries.remove(index); true
    } else { false }
}
pub(super) fn notify(scale: f32) -> Result<(), CallbackFailure> {
    // Only weak references are snapshotted. A later listener can still disappear while an
    // earlier callback runs; each selected listener stays alive across its own invocation.
    let snapshot = LISTENERS.lock().unwrap_or_else(|error| error.into_inner()).clone();
    for weak in snapshot {
        if let Some(listener) = weak.upgrade() {
            let failure = unsafe { (listener.0.changed)(listener.0.owner.as_ptr(), scale) };
            if !failure.is_null() {
                return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
            }
        }
    }
    Ok(())
}
