// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Float.parseFloat SDK preserving nullable input and owned exception.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_float_parse_client;

use native_handler_runtime::CallbackFailure;
/// Original Double.parseDouble(String) on the shared CoreOj parser.
pub fn parse_double(input: Option<&[u16]>) -> Result<f64, CallbackFailure> {
    extern "C" { fn native_double_parse_double_sdk(input: *const u16, length: usize,
        present: bool, output: *mut f64) -> *mut std::ffi::c_void; }
    let mut output = 0.0;
    let cause = unsafe { native_double_parse_double_sdk(input.map_or(std::ptr::null(), <[u16]>::as_ptr),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if cause.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
extern "C" {
    fn native_float_parse_float_sdk(input: *const u16, length: usize, present: bool,
        output: *mut f32) -> *mut std::ffi::c_void;
}
/// Float.parseFloat(String), preserving the exact original UTF-16 input/root.
pub fn parse_float(input: Option<&[u16]>) -> Result<f32, CallbackFailure> {
    let mut output = 0.0;
    let error = unsafe { native_float_parse_float_sdk(
        input.map_or(std::ptr::null(), |value| value.as_ptr()),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if error.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
