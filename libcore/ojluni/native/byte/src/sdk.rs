// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original Byte.parseByte SDK; parser state and errors stay CoreOj.

#[cfg(not(native_framework_libcore))]
extern crate self as native_byte_parse_client;

use native_handler_runtime::CallbackFailure;
/// Original Byte.parseByte(String) nullable input and signed byte result.
pub fn parse_byte(input: Option<&[u16]>) -> Result<i8, CallbackFailure> {
    extern "C" { fn native_byte_parse_byte_sdk(input: *const u16, length: usize,
        present: bool, output: *mut i8) -> *mut std::ffi::c_void; }
    let mut output = 0;
    let cause = unsafe { native_byte_parse_byte_sdk(input.map_or(std::ptr::null(), <[u16]>::as_ptr),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if cause.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
