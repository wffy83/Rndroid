// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/jank/InteractionJankMonitor.java
// Copyright (C) 2020 The Android Open Source Project

//! Pure original InteractionJankMonitor getter/lease, without a copied singleton.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// The original Frame singleton supplied to OneHanded's actual constructor.
#[derive(Clone)]
pub struct InteractionJankMonitor(SharedReference);
impl InteractionJankMonitor {
    /// Begins tracing on the same attached View and its original Handler and Renderer.
    pub fn begin(&self, view: &Reference, cuj: i32) -> Result<bool, CallbackFailure> {
        let mut outcome = false;
        let failure = unsafe { native_interaction_jank_monitor_sdk_begin_view(self.0.as_reference(), view, cuj, &mut outcome) };
        if failure.is_null() { Ok(outcome) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Ends tracking and lets the same session drain its final frames.
    pub fn end(&self, cuj: i32) -> Result<bool, CallbackFailure> {
        let mut outcome = false;
        let failure = unsafe { native_interaction_jank_monitor_sdk_end(self.0.as_reference(), cuj, &mut outcome) };
        if failure.is_null() { Ok(outcome) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original request event and same live-session cancellation, including a false result.
    pub fn cancel(&self,cuj:i32)->Result<bool,CallbackFailure>{
        extern "C"{fn native_interaction_jank_monitor_sdk_cancel(value:*const Reference,cuj:i32,out:*mut bool)->*mut c_void;}
        let mut result=false;let failure=unsafe{native_interaction_jank_monitor_sdk_cancel(self.0.as_reference(),cuj,&mut result)};
        if failure.is_null(){Ok(result)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original getInstance; a real constructor/permission failure is not a null argument.
    pub fn get_instance() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_interaction_jank_monitor_sdk_get_instance(output.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Same original monitor reference; no begin/session operation is implied.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_interaction_jank_monitor_sdk_get_instance(output: *mut Reference) -> *mut c_void;
    fn native_interaction_jank_monitor_sdk_begin_view(value: *const Reference, view: *const Reference,
        cuj: i32, out: *mut bool) -> *mut c_void;
    fn native_interaction_jank_monitor_sdk_end(value: *const Reference, cuj: i32, out: *mut bool) -> *mut c_void;
}
