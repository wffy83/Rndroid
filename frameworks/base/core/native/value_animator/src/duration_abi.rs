// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use native_application_abi::SharedReference;
use std::ffi::c_void;
/// The callback reference and its failure stay owned by their original image/Runtime.
#[repr(C)]
#[derive(Clone)]
pub struct ScaleCallback {
    pub owner: SharedReference,
    pub changed: unsafe extern "C" fn(*const c_void, f32) -> *mut c_void,
}
