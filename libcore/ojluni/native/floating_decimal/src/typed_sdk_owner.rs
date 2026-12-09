// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Float.parseFloat exception owner in the original core-oj product.
use native_handler_runtime::CallbackFailure;
/// Double.parseDouble's original shared parser and NumberFormat producer.
pub fn parse_double(input: Option<&[u16]>) -> Result<f64, CallbackFailure> {
    let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    crate::native_floating_decimal::parse_double_utf16(input).map_err(|message| unsafe {
        let owned = crate::native_throwable_sdk_owner::native_number_format_exception_sdk_new_message(
            message.as_ptr(), message.len());
        native_throwable_sdk::constructor_failure(owned)
    })
}
/// Original Double.parseDouble SDK, transferring its actual checked result.
/// # Safety
/// Present input spans length UTF-16 units; output is written only on success.
// API: M:java.lang.Double#parseDouble(String)
#[no_mangle]
pub unsafe extern "C" fn native_double_parse_double_sdk(input: *const u16, length: usize,
    present: bool, output: *mut f64) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_double(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Uses the same FloatingDecimal parser and its original NumberFormat payload.
pub fn parse_float(input: Option<&[u16]>) -> Result<f32, CallbackFailure> {
    let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    crate::native_floating_decimal::parse_float_utf16(input).map_err(|message| unsafe {
        let owned = crate::native_throwable_sdk_owner::native_number_format_exception_sdk_new_message(
            message.as_ptr(), message.len());
        native_throwable_sdk::constructor_failure(owned)
    })
}
/// # Safety
/// Present input is live for length UTF-16 units; output is writable only on
/// success. The returned non-null Throwable/CF is uniquely owned by the caller.
// API: M:java.lang.Float#parseFloat(String)
#[no_mangle]
pub unsafe extern "C" fn native_float_parse_float_sdk(input: *const u16, length: usize,
    present: bool, output: *mut f32) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_float(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
