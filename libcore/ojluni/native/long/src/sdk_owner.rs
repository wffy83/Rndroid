// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Long API entry in the original CoreOj product; the parser remains the original Long owner.

#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_long_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_java_lang_object;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

/// Actual canonical Long objects, cache and primitive/Object observations.
pub mod object_owner;
use native_handler_runtime::CallbackFailure;

/// Same original Long.toString(long) for in-platform consumers of this owner.
pub fn decimal_string(value: i64) -> Result<Vec<u16>, CallbackFailure> {
    native_long_client::decimal_string(value)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
/// Same original primitive getChars body; no intermediate String allocation.
pub fn decimal_chars(value:i64,buffer:&mut [u16;20])->&[u16]{
    native_long_client::decimal_chars(value,buffer)
}

/// Original public Long.toString(long), borrowing only this call's Core result.
/// # Safety
/// Receiver/context are live until return; the span cannot escape. False reports
/// failure to allocate the SDK String, and returns the original shared OOME.
// API: M:java.lang.Long#toString(long)
#[no_mangle]
pub unsafe extern "C" fn native_long_to_string_sdk(value: i64, context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize) -> bool) -> *mut std::ffi::c_void {
    match decimal_string(value) {
        Ok(text) if receive(context, text.as_ptr(), text.len()) => std::ptr::null_mut(),
        Ok(_) => native_throwable_sdk::out_of_memory_failure().into_owned_handle(),
        Err(error) => error.into_owned_handle(),
    }
}

/// Long.parseLong(String), including the original UTF-16/Character.digit algorithm.
pub fn parse_long(input: Option<&[u16]>) -> Result<i64, CallbackFailure> {
    parse_long_radix(input, 10)
}
/// Original Long.parseLong(String,int) for same-platform consumers. The exact
/// parser/NumberFormatException/OOME producer is shared with the decimal API.
pub fn parse_long_radix(input: Option<&[u16]>, radix: i32) -> Result<i64, CallbackFailure> {
    match native_long_client::parse_radix(input, radix) {
        Ok(value) => Ok(value),
        Err(native_long_client::ParseLongError::Allocation) => {
            Err(native_throwable_sdk::out_of_memory_failure())
        }
        Err(native_long_client::ParseLongError::NumberFormat(message)) => {
            let original = unsafe {
                crate::native_throwable_sdk_owner::native_number_format_exception_sdk_new_message(
                    message.as_ptr(),
                    message.len(),
                )
            };
            Err(unsafe { native_throwable_sdk::constructor_failure(original) })
        }
    }
}

/// Original Long.parseLong SDK; the same failure transfers to the caller once.
/// # Safety
/// Present input borrows length UTF-16 units; output is writable for this call.
// API: M:java.lang.Long#parseLong(String)
#[no_mangle]
pub unsafe extern "C" fn native_long_parse_long_sdk(
    input: *const u16,
    length: usize,
    present: bool,
    output: *mut i64,
) -> *mut std::ffi::c_void {
    let input = if !present {
        None
    } else if length == 0 {
        Some(&[][..])
    } else {
        Some(std::slice::from_raw_parts(input, length))
    };
    match parse_long(input) {
        Ok(value) => {
            *output = value;
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
