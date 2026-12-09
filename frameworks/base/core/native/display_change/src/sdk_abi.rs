// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Exact same-version representations of the original display-change classes.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// APP's actual Binder subclass object/override, not a Framework class label.
#[repr(C)]
#[derive(Clone)]
pub struct ControllerCallbacks {
    /// Original subclass allocation. Its enclosing DisplayController edge is weak.
    pub object: SharedReference,
    /// Immutable actual construction class (UTF-8), borrowed with that object.
    pub class_name: *const u8,
    /// Byte length of that same immutable declaration.
    pub class_name_length: usize,
    /// Original override; info and callback are nullable synchronous borrows.
    pub on_display_change: unsafe extern "C" fn(*const c_void, i32, i32, i32,
        *const Reference, *const Reference) -> *mut c_void,
}
// Actual constructor contract: immutable class bytes and thread-safe operations,
// supplying code remains protected by the object holder's independent source lease.
unsafe impl Send for ControllerCallbacks {}
unsafe impl Sync for ControllerCallbacks {}
