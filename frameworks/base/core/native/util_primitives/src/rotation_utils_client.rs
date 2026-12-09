// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The shared RotationUtils Insets operation on immediately consumed coordinates.

use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Calls RotationUtils.rotateInsets with Insets.of and reads the returned immutable fields.
/// Coordinates are left, top, right, bottom. Their object identities stay in Framework.
pub fn rotate_insets(insets: [i32; 4], rotation: i32) -> Result<[i32; 4], CallbackFailure> {
    let mut rotated = [0; 4];
    let failure = unsafe {
        native_rotation_utils_sdk_rotate_insets(insets.as_ptr(), rotation, rotated.as_mut_ptr())
    };
    if failure.is_null() {
        Ok(rotated)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

extern "C" {
    fn native_rotation_utils_sdk_rotate_insets(
        insets: *const i32, rotation: i32, rotated: *mut i32,
    ) -> *mut c_void;
}
