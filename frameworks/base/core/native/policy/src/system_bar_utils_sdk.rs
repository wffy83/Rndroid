// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK of the original shared SystemBarUtils Resources overload.
#![deny(missing_docs)]
use native_display_info_sdk::CutoutReference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::ffi::c_void;
mod system_bar_utils_context_sdk;
pub use system_bar_utils_context_sdk::status_bar_height_for_rotation;

/// Calls the same Framework calculation with this Resources object and cutout.
pub fn status_bar_height(resources: &Resources, cutout: Option<&CutoutReference>)
    -> Result<i32, CallbackFailure> {
    let mut output = 0;
    let failure = unsafe { native_system_bar_utils_sdk_get_status_bar_height(
        resources.borrowed_handle(), cutout.map_or(std::ptr::null(), |value| value),
        &mut output) };
    if failure.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_system_bar_utils_sdk_get_status_bar_height(resources: *const c_void,
        cutout: *const CutoutReference, output: *mut i32) -> *mut c_void;
}
