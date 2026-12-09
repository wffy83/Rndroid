// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputMonitor.java
// Copyright (C) 2019 The Android Open Source Project

//! Original InputMonitor API object lease/read/release projection.
use super::InputMonitor;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Issues the SAME Framework object; no constructor, IPC or object copy occurs here.
pub fn reference(value: Arc<InputMonitor>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
// API: M:android.hardware.input.InputManagerGlobal#monitorGestureInput(String,int)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<InputMonitor>()); }
// API: M:android.hardware.input.InputManagerGlobal#monitorGestureInput(String,int)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<InputMonitor>())); }
unsafe fn object(value: *const Reference) -> Result<Arc<InputMonitor>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: InputMonitor object is not its same Frame API issuer")));
    }
    retain(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
}
/// Original getInputChannel getter, retaining the same final field allocation.
/// # Safety
/// Original SDK loan is live and output is exclusively writable/uninitialized.
// API: M:android.view.InputMonitor#getInputChannel()
#[no_mangle]
pub unsafe extern "C" fn native_input_monitor_sdk_input_channel(value: *const Reference,
    output: *mut Reference) -> *mut c_void {
    finish((|| {
        let value = object(value)?;
        if output.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        // Uses the paired InputEventReceiver's actual InputChannel issuer. No
        // monitor-owned second handle/layout or duplicate endpoint is created.
        output.write(crate::native_input_event_receiver::sdk_owner::input_channel_reference(value.input_channel()));
        Ok(())
    })())
}
/// Original dispose, without silently discarding the host's RemoteException.
/// # Safety
/// The same live original API object is retained throughout this synchronous call.
// API: M:android.view.InputMonitor#dispose()
#[no_mangle]
pub unsafe extern "C" fn native_input_monitor_sdk_dispose(value: *const Reference) -> *mut c_void {
    finish(object(value).and_then(|value| value.dispose()))
}
/// Transfers the current touch stream to this gesture monitor.
/// # Safety
/// The original InputMonitor lease stays live through this call.
// API: M:android.view.InputMonitor#pilferPointers()
#[no_mangle]
pub unsafe extern "C" fn native_input_monitor_sdk_pilfer_pointers(value: *const Reference) -> *mut c_void {
    finish(object(value).and_then(|value| value.pilfer_pointers()))
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
