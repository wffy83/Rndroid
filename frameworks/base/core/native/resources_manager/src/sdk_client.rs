// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ResourcesManager.java
// Copyright (C) 2013 The Android Open Source Project

//! Stateless original ResourcesManager API over its same process singleton.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use binder::{SpIBinder, unstable_api::AsNative};
use std::ffi::c_void;
/// Original updateResourcesForActivity; retains the token and same configuration input.
pub fn update_resources_for_activity(token: &SpIBinder, configuration: Option<&Configuration>,
    display_id: i32) -> Result<(), CallbackFailure> {
    extern "C" { fn native_resources_manager_sdk_update_resources_for_activity(token: *const c_void,
        configuration: *const Reference, display: i32) -> *mut c_void; }
    let failure = unsafe { native_resources_manager_sdk_update_resources_for_activity(
        token.as_native().cast(), configuration.map_or(std::ptr::null(), |value| value.as_reference()), display_id) };
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
