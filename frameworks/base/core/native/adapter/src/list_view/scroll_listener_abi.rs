// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-version transport for the original owner-local OnScrollListener.
use super::CallbackView;
use native_application_abi::Reference;
use std::ffi::c_void;

#[repr(C)]
/// Original OnScrollListener callbacks retained and invoked on the installing Looper.
pub struct ScrollListener {
    /// The listener instance and its retain/release operations.
    pub instance: Reference,
    /// Receives the three live row counts on the original list.
    pub scroll: unsafe extern "C" fn(*const c_void, &CallbackView, i32, i32, i32) -> *mut c_void,
    /// Receives an original Android scroll state change.
    pub state: unsafe extern "C" fn(*const c_void, &CallbackView, i32) -> *mut c_void,
}
