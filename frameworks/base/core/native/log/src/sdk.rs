// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Log.e SDK; conversion and the original liblog backend remain in Framework.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
extern "C" {
    fn native_log_sdk_error(tag: *const u16, tag_len: usize, message: *const u16,
        message_len: usize, output: *mut i32) -> *mut c_void;
}
/// Original nullable Log.e overload, retaining its actual owned null-message failure.
pub fn error_nullable(tag: Option<&[u16]>, message: Option<&[u16]>)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let mut output = -1;
    let failure = unsafe { native_log_sdk_error(
        tag.map_or(std::ptr::null(), |value| value.as_ptr()), tag.map_or(0, <[u16]>::len),
        message.map_or(std::ptr::null(), |value| value.as_ptr()), message.map_or(0, <[u16]>::len),
        &mut output) };
    if failure.is_null() { Ok(output) } else {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
    }
}
/// Config's original non-null Log.e(String,String), one record without an appended newline.
pub fn error(tag: &str, message: &str) -> i32 {
    // The producer returns a Throwable only for absent message, which these two required values
    // cannot represent. liblog's original negative status is returned, not raised or defaulted.
    error_nullable(Some(&tag.to_utf16_vec()),
        Some(&message.to_utf16_vec()))
        .expect("required Log message cannot take the nullable failure branch")
}
