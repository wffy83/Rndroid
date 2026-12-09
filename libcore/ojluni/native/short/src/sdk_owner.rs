// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Short.parseShort decimal overload in the CoreOj product.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
/// Short.parseShort(String) delegates to radix 10 and the shared Integer owner.
pub fn parse_short(input: Option<&[u16]>) -> Result<i16, CallbackFailure> {
    let value = crate::native_integer_sdk_owner::parse_int_radix(input, 10)?;
    if (-32768..=32767).contains(&value) { return Ok(value as i16); }
    let mut message = "Value out of range. Value:\"".to_utf16_vec();
    message.extend_from_slice(input.expect("successful Integer.parseInt checked input"));
    message.extend("\" Radix:10".encode_utf16());
    Err(native_throwable_sdk::number_format_message(Some(&message)))
}
/// Original Short.parseShort API; a non-null failure transfers its original CF.
/// # Safety
/// Present input spans length UTF-16 units; output is written only on success.
// API: M:java.lang.Short#parseShort(String)
#[no_mangle]
pub unsafe extern "C" fn native_short_parse_short_sdk(input: *const u16, length: usize,
    present: bool, output: *mut i16) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_short(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
