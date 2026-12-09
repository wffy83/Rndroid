// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/OverScroller.java
// Copyright (C) 2010 The Android Open Source Project

//! Existing Android Interpolator argument to the original OverScroller API.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// The declaring Android Interpolator's implementation.
pub trait Interpolation: Send + Sync + 'static {
    /// Executes the original getInterpolation method.
    fn interpolate(&self, input: f32) -> Result<f32, CallbackFailure>;
}

/// Only the actual getInterpolation operation and its same declaring instance.
/// This transports no Android scroll state or Rust trait object across images.
#[repr(C)]
#[derive(Clone)]
pub struct Interpolator {
    instance: SharedReference,
    interpolate: unsafe extern "C" fn(*const c_void, f32, *mut f32) -> *mut c_void,
}

impl Interpolator {
    /// Keeps the same declaring allocation through all original callback invocations.
    pub fn new<T: Interpolation>(instance: Arc<T>) -> Self {
        // The same T supplies the payload, its ownership operations and its callback.
        let instance = unsafe {
            SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(instance).cast(), retain::<T>, release::<T>,
            ))
        };
        Self { instance, interpolate: receive::<T> }
    }

    /// Calls getInterpolation on the same declaring object.
    pub fn get_interpolation(&self, input: f32) -> Result<f32, CallbackFailure> {
        let mut output = 0.0;
        let failure = unsafe { (self.interpolate)(self.instance.as_ptr(), input, &mut output) };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn retain<T: Interpolation>(instance: *const c_void) {
    unsafe { Arc::increment_strong_count(instance.cast::<T>()) };
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn release<T: Interpolation>(instance: *const c_void) {
    drop(unsafe { Arc::from_raw(instance.cast::<T>()) });
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn receive<T: Interpolation>(
    instance: *const c_void, input: f32, output: *mut f32,
) -> *mut c_void {
    let instance = unsafe { &*instance.cast::<T>() };
    match instance.interpolate(input) {
        Ok(value) => {
            unsafe { output.write(value) };
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
