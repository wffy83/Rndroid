// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/RemoteCallbackList.java
// Copyright (C) 2008 The Android Open Source Project

//! Reached RemoteCallbackList API leases; membership/death/active broadcast stay in this owner.
use super::{RemoteCallbackList, CallbackSnapshot};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

#[derive(Debug)]
struct ListFailure(String);
impl std::fmt::Display for ListFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(&self.0) }
}
impl std::error::Error for ListFailure {}
fn failure(value: String) -> *mut c_void { CallbackFailure::new(ListFailure(value)).into_owned_handle() }
// API: C:android.os.RemoteCallbackList#<init>()
unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<RemoteCallbackList>());
}
// API: C:android.os.RemoteCallbackList#<init>()
unsafe extern "C" fn release(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<RemoteCallbackList>()));
}
/// Constructs one original instance without Binder registration or extra callback state.
// API: C:android.os.RemoteCallbackList#<init>()
#[no_mangle]
pub extern "C" fn native_remote_callback_list_sdk_new() -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(RemoteCallbackList::new()).cast(), retain, release) }
}
/// Retains the original active snapshot and its original finish-on-drop contract.
///
/// # Safety
/// Owner is live; count and snapshot are writable output slots for this synchronous call.
// API: M:android.os.RemoteCallbackList#beginBroadcast()
#[no_mangle]
pub unsafe extern "C" fn native_remote_callback_list_sdk_begin(owner: *const c_void,
    count: *mut usize, snapshot: *mut *mut c_void) -> *mut c_void {
    let owner = std::mem::ManuallyDrop::new(Arc::from_raw(owner.cast::<RemoteCallbackList>()));
    match owner.begin_broadcast() {
        Ok(value) => {
            *count = value.callbacks().len();
            *snapshot = Box::into_raw(Box::new(value)).cast();
            std::ptr::null_mut()
        }
        Err(error) => failure(error),
    }
}
/// Consumes the snapshot at the caller's existing finishBroadcast point.
///
/// # Safety
/// Snapshot is one unreleased owned result from beginBroadcast; this consumes it exactly once.
// API: M:android.os.RemoteCallbackList#finishBroadcast()
#[no_mangle]
pub unsafe extern "C" fn native_remote_callback_list_sdk_finish(snapshot: *mut c_void) -> *mut c_void {
    let value = *Box::from_raw(snapshot.cast::<CallbackSnapshot>());
    value.finish().err().map_or(std::ptr::null_mut(), failure)
}
/// Releases an unfinished API result using its original native finally/Drop behavior.
///
/// # Safety
/// Snapshot is one unreleased owned beginBroadcast result, consumed once.
// API: M:android.os.RemoteCallbackList#finishBroadcast()
#[no_mangle]
pub unsafe extern "C" fn native_remote_callback_list_sdk_snapshot_release(snapshot: *mut c_void) {
    drop(Box::from_raw(snapshot.cast::<CallbackSnapshot>()));
}
