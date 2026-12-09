// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputMonitor.java
// Copyright (C) 2019 The Android Open Source Project

//! Stateless InputMonitor field/dispose API SDK. Original object, channel,
//! SurfaceControl and host Binder remain in the original Framework product.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_monitor_sdk;

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// Lease of the actual Framework InputMonitor value returned by InputManagerGlobal.
#[derive(Clone)]
pub struct InputMonitor(SharedReference);
impl InputMonitor {
    /// # Safety
    /// Reference transfers one owned object from this exact Framework API issuer.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        // The actual immutable Arc holds a Binder host and the original shared channel and surface.
        Self(SharedReference::from_owned(reference))
    }
    /// Returns the SAME channel, not a fresh endpoint or APP-side channel state.
    pub fn input_channel(&self) -> Result<Reference, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_input_monitor_sdk_input_channel(self.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original channel -> surface -> host release, including original Remote rethrow.
    pub fn dispose(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_input_monitor_sdk_dispose(self.as_reference()) })
    }
    /// Transfers the current pointer stream to the same original monitor.
    pub fn pilfer_pointers(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_input_monitor_sdk_pilfer_pointers(self.as_reference()) })
    }
    /// Same object identity/code lease, without exposing its private field layout.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
extern "C" {
    fn native_input_monitor_sdk_input_channel(monitor: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_input_monitor_sdk_dispose(monitor: *const Reference) -> *mut c_void;
    fn native_input_monitor_sdk_pilfer_pointers(monitor: *const Reference) -> *mut c_void;
}
