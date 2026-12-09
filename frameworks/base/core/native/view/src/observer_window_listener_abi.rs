// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Android window-listener API arguments. Neither an owner nor a new
//! generic callback table: both events carry one original listener allocation.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Borrowed window-listener registration metadata for the same callback object.
#[repr(C)]
pub struct WindowListener {
    /// Original opaque callback allocation, independent of this metadata envelope.
    pub instance: Reference,
    /// Focus uses 0/1; visibility is the unchanged original i32 value.
    pub invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
}
