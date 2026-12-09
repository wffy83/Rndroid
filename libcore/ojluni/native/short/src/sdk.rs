// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Short.parseShort SDK, not an APP-side parser/boxed-class copy.

#[cfg(not(native_framework_libcore))]
extern crate self as native_short_parse_client;

use native_handler_runtime::CallbackFailure;
/// Original Short.parseShort(String), including nullable and overflow failures.
pub fn parse_short(input: Option<&[u16]>) -> Result<i16, CallbackFailure> {
    extern "C" { fn native_short_parse_short_sdk(input: *const u16, length: usize,
        present: bool, output: *mut i16) -> *mut std::ffi::c_void; }
    let mut output = 0;
    let cause = unsafe { native_short_parse_short_sdk(input.map_or(std::ptr::null(), <[u16]>::as_ptr),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if cause.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
