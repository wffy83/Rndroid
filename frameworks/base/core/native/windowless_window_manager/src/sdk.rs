// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowlessWindowManager.java
// Copyright (C) 2019 The Android Open Source Project

//! Stateless API projection of the same Framework WindowlessWindowManager superclass.
use native_application_abi::{Reference, SharedReference};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original Frame superclass state; cloning retains that exact object.
#[derive(Clone)]
pub struct WindowlessWindowManager(SharedReference);
impl WindowlessWindowManager {
    /// Actual SplitWindowManager/SplitDecorManager super(config,null,null).
    pub fn new_null_surface(configuration: Option<&Configuration>) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_windowless_window_manager_sdk_new_null_surface(
            configuration.map_or(std::ptr::null(), |value| value.as_reference()), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original superclass setConfiguration, before subclass Context replacement.
    pub fn set_configuration(&self, configuration: Option<&Configuration>) -> Result<(), CallbackFailure> {
        result(unsafe { native_windowless_window_manager_sdk_set_configuration(
            self.0.as_reference(), configuration.map_or(std::ptr::null(), |value| value.as_reference())) })
    }
}
extern "C" {
    fn native_windowless_window_manager_sdk_new_null_surface(configuration: *const Reference,
        output: *mut Reference) -> *mut c_void;
    fn native_windowless_window_manager_sdk_set_configuration(value: *const Reference,
        configuration: *const Reference) -> *mut c_void;
}
fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
