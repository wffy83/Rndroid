// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless API projection of the one Framework LatencyTracker holder.
use native_application_abi::{Context, Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_latency_tracker_sdk_get_instance(context: *const Context,
        output: *mut Reference) -> *mut c_void;
}
/// Same process-static tracker. This lease does not contain a session or copied enabled bit.
#[derive(Clone)]
pub struct LatencyTracker(SharedReference);
impl LatencyTracker {
    /// Original getInstance(context) evaluates the already supplied Context, but
    /// the shared static initializer obtains currentApplication independently.
    pub fn get_instance(context: &Context) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_latency_tracker_sdk_get_instance(context, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrows the original holder's producer-issued object, not mutable tracker state.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
