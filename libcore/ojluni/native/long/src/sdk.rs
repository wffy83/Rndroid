// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Long SDK; no parser or Throwable owner is copied into an APP.
#[path="object_client.rs"] mod object;
pub use object::Long;
use native_handler_runtime::CallbackFailure;

/// Original Long.toString(long), with text borrowed from the single Core owner.
pub fn to_string(value: i64) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" { fn native_long_to_string_sdk(value: i64, context: *mut std::ffi::c_void,
        receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize) -> bool) -> *mut std::ffi::c_void; }
    // API: M:java.lang.Long#toString(long)
    unsafe extern "C" fn receive(context: *mut std::ffi::c_void, data: *const u16, len: usize) -> bool {
        let output = &mut *context.cast::<Vec<u16>>();
        if output.try_reserve_exact(len).is_err() { return false; }
        if len != 0 { output.extend_from_slice(std::slice::from_raw_parts(data, len)); }
        true
    }
    let mut output = Vec::new();
    let error = unsafe { native_long_to_string_sdk(value, (&mut output as *mut Vec<u16>).cast(), receive) };
    if error.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Original Long.parseLong(String), returning the same CoreOj NumberFormatException.
pub fn parse_long(input: Option<&[u16]>) -> Result<i64, CallbackFailure> {
    extern "C" {
        fn native_long_parse_long_sdk(input: *const u16, length: usize, present: bool,
            output: *mut i64) -> *mut std::ffi::c_void;
    }
    let mut output = 0;
    let error = unsafe { native_long_parse_long_sdk(input.map_or(std::ptr::null(), <[u16]>::as_ptr),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if error.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
