// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Byte.parseByte decimal overload in the CoreOj product.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
/// Byte.parseByte(String) delegates to its radix-10 overload, after the same
/// Integer.parseInt validation. It does not use Rust's ASCII byte parser.
pub fn parse_byte(input: Option<&[u16]>) -> Result<i8, CallbackFailure> {
    let value = crate::native_integer_sdk_owner::parse_int_radix(input, 10)?;
    if (-128..=127).contains(&value) { return Ok(value as i8); }
    let mut message = "Value out of range. Value:\"".to_utf16_vec();
    message.extend_from_slice(input.expect("successful Integer.parseInt checked input"));
    message.extend("\" Radix:10".encode_utf16());
    Err(native_throwable_sdk::number_format_message(Some(&message)))
}
/// Original Byte.parseByte API over the same concrete Throwable owner.
/// # Safety
/// Present input spans length UTF-16 units; output is written only on success.
// API: M:java.lang.Byte#parseByte(String)
#[no_mangle]
pub unsafe extern "C" fn native_byte_parse_byte_sdk(input: *const u16, length: usize,
    present: bool, output: *mut i8) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_byte(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
