// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Local APP boundary containment; Android failures pass through unchanged.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

pub fn invoke(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(CallbackFailure::new(AppCallbackPanic)))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct AppCallbackPanic;
impl std::fmt::Display for AppCallbackPanic {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Native Launcher callback panicked at its original APP boundary")
    }
}
impl std::error::Error for AppCallbackPanic {}
