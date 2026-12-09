// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/SomeArgs.java
// Copyright (C) 2012 The Android Open Source Project

//! Stateless client of Framework's original SomeArgs fields and shared pool.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, runnable_abi::Object};
use std::ffi::c_void;
use binder::{SpIBinder, unstable_api::{AIBinder, AsNative, new_spibinder}};

extern "C" {
    fn native_some_args_sdk_obtain(output: *mut Reference);
    fn native_some_args_sdk_integer_fields(value: *const Reference,
        input: *const [i32; 4], output: *mut [i32; 4]) -> *mut c_void;
    fn native_some_args_sdk_recycle(value: *const Reference) -> *mut c_void;
    fn native_some_args_sdk_message_object(value: *const Reference, output: *mut Object) -> *mut c_void;
    fn native_some_args_sdk_binder_arg1(value: *const Reference, write: bool,
        input: *mut AIBinder, output: *mut *mut AIBinder) -> *mut c_void;
    fn native_some_args_sdk_transition_times(value: *const Reference, write: bool,
        first: i64, second: i64, output: *mut [i64; 2]) -> *mut c_void;
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Same mutable original allocation; Clone retains identity and does not obtain from the pool.
#[derive(Clone)]
pub struct SomeArgs(Reference);
impl SomeArgs {
    /// Borrows this same Framework object for another Android API field projection.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original SomeArgs.obtain, sharing the actual Framework pool.
    pub fn obtain() -> Self {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { native_some_args_sdk_obtain(output.as_mut_ptr()); Self(output.assume_init()) }
    }
    /// Writes original argi1 through argi4 before sending or after the receiver owns the message.
    pub fn set_integers(&self, values: [i32; 4]) -> Result<(), CallbackFailure> {
        complete(unsafe { native_some_args_sdk_integer_fields(&self.0, &values, std::ptr::null_mut()) })
    }
    /// Reads original argi1 through argi4 at the caller's actual field-read point.
    pub fn integers(&self) -> Result<[i32; 4], CallbackFailure> {
        let mut values = [0; 4];
        complete(unsafe { native_some_args_sdk_integer_fields(&self.0, std::ptr::null(), &mut values) })?;
        Ok(values)
    }
    /// Explicit original recycle, including duplicate-recycle failure and wait-state behavior.
    pub fn recycle(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_some_args_sdk_recycle(&self.0) })
    }
    /// Retained original SomeArgs as the actual non-Parcelable Message.obj.
    pub fn message_object(&self) -> Result<Object, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_some_args_sdk_message_object(&self.0, output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Acquires the original object supplied by Message.obj. The owner validates its class
    /// before any concrete allocation read; neither a wrapper identity nor a copied event is used.
    pub fn from_message_object(value: &Object) -> Result<Self, CallbackFailure> {
        let result = Self(value.instance.clone());
        result.integers()?;
        Ok(result)
    }
    /// Original nullable arg1 assignment for the IME IBinder token, retaining the same Binder.
    pub fn set_binder_arg1(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        complete(unsafe { native_some_args_sdk_binder_arg1(&self.0, true,
            token.map_or(std::ptr::null_mut(), |token| token.as_native().cast_mut()), std::ptr::null_mut()) })
    }
    /// The same nullable token in arg1. A retained clone may outlive explicit SomeArgs.recycle.
    pub fn binder_arg1(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        complete(unsafe { native_some_args_sdk_binder_arg1(&self.0, false, std::ptr::null_mut(), &mut output) })?;
        Ok(unsafe { new_spibinder(output) })
    }
    /// Assigns the same original boxed-Long arg1/arg2 fields for the transition message.
    pub fn set_transition_times(&self, start_time: i64, duration: i64) -> Result<(), CallbackFailure> {
        complete(unsafe { native_some_args_sdk_transition_times(&self.0, true,
            start_time, duration, std::ptr::null_mut()) })
    }
    /// Original casts/longValue reads at the receiver's callback point.
    pub fn transition_times(&self) -> Result<[i64; 2], CallbackFailure> {
        let mut output = [0; 2];
        complete(unsafe { native_some_args_sdk_transition_times(&self.0, false, 0, 0, &mut output) })?;
        Ok(output)
    }
}
