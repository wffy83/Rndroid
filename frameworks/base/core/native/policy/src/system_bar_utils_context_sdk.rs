// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Context overload of the same shared Framework SystemBarUtils API.
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original getStatusBarHeightForRotation, using this Context's actual Display,
/// cutout, rotation and resources. No geometry is reconstructed in the APP.
pub fn status_bar_height_for_rotation(context: &Context, rotation: i32) -> Result<i32, CallbackFailure> {
    extern "C" { fn native_system_bar_utils_sdk_get_status_bar_height_for_rotation(
        context: *const c_void, target_rotation: i32, output: *mut i32) -> *mut c_void; }
    let mut output = 0;
    let error = unsafe { native_system_bar_utils_sdk_get_status_bar_height_for_rotation(
        context.as_abi().object.as_ptr(), rotation, &mut output) };
    if error.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
