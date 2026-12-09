// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/OrientationEventListener.java
// Copyright (C) 2008 The Android Open Source Project

//! Stateless original OrientationEventListener APIs and actual APP override.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, ViewWeak};
use std::{ffi::c_void, mem::MaybeUninit, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};
/// Same original inward listener member.
#[derive(Clone)]
pub struct OrientationEventListener {
    object: SharedReference,
}
impl OrientationEventListener {
    /// Constructs the original sensor listener and pairs it with its callback.
    /// A View-backed callback supplies the same enclosing View's weak handle.
    /// SensorManager still selects the original delivery Looper.
    pub fn new<T: Send + Sync + 'static>(
        context: &ConstructorContext,
        enclosing: Option<&ViewWeak>,
        body: T,
        image: &SourceBinding,
        invoke: fn(&T, i32) -> Result<(), CallbackFailure>,
    ) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_orientation_event_listener_sdk_new(
                context: *const ConstructorContext,
                enclosing: *const native_view_client::object_abi::Weak,
                instance: *const SharedReference,
                invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
                image: *const SharedReference,
                output: *mut SharedReference,
            ) -> *mut c_void;
        }
        let callback = Arc::new(Callback { body, invoke });
        let instance = unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(callback).cast(), retain::<T>, release::<T>,
        )) };
        let mut output = MaybeUninit::uninit();
        let enclosing = enclosing.map_or(std::ptr::null(), |view| view.as_metadata());
        unsafe {
            check(native_orientation_event_listener_sdk_new(
                context, enclosing, &instance, on_orientation_changed::<T>, image.weak_owner(),
                output.as_mut_ptr(),
            ))?;
            Ok(Self { object: output.assume_init() })
        }
    }
    /// Queries the original listener's actual default-sensor detection result.
    pub fn can_detect_orientation(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_orientation_event_listener_sdk_can_detect(
                input: *const Reference,
                output: *mut bool,
            ) -> *mut c_void;
        }
        let mut output = false;
        unsafe {
            check(native_orientation_event_listener_sdk_can_detect(
                self.object.as_reference(),
                &mut output,
            ))?;
        }
        Ok(output)
    }
    /// Enables the original sensor listener at its actual registration point.
    pub fn enable(&self) -> Result<(), CallbackFailure> {
        self.set_enabled(true)
    }
    /// Disables that same original sensor listener without replacing its object.
    pub fn disable(&self) -> Result<(), CallbackFailure> {
        self.set_enabled(false)
    }
    fn set_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_orientation_event_listener_sdk_enable(
                input: *const Reference,
                enabled: bool,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_orientation_event_listener_sdk_enable(
                self.object.as_reference(),
                enabled,
            ))
        }
    }
}
struct Callback<T> {
    body: T,
    invoke: fn(&T, i32) -> Result<(), CallbackFailure>,
}
// API: C:android.view.OrientationEventListener#<init>(android.content.Context)
unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<Callback<T>>()) };
}
// API: C:android.view.OrientationEventListener#<init>(android.content.Context)
unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<Callback<T>>()) });
}
// API: M:android.view.OrientationEventListener#onOrientationChanged(int)
unsafe extern "C" fn on_orientation_changed<T: Send + Sync>(data: *const c_void, orientation: i32) -> *mut c_void {
    let callback = unsafe { &*data.cast::<Callback<T>>() };
    catch_unwind(AssertUnwindSafe(|| (callback.invoke)(&callback.body, orientation)))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Orientation callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(value))
    }
}
