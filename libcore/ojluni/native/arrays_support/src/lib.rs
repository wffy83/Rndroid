// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original jdk.internal.util.ArraysSupport.newLength/hugeLength only.

#[cfg(not(native_framework_libcore))]
extern crate self as native_arrays_support;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
const SOFT_MAX_ARRAY_LENGTH: i32 = i32::MAX - 8;
/// Original preferred/huge array-length selection and overflow OutOfMemoryError.
pub fn new_length(old_length: i32, minimum_growth: i32, preferred_growth: i32) -> Result<i32, CallbackFailure> {
    let preferred_length = old_length.wrapping_add(minimum_growth.max(preferred_growth));
    if preferred_length > 0 && preferred_length <= SOFT_MAX_ARRAY_LENGTH { return Ok(preferred_length); }
    let minimum_length = old_length.wrapping_add(minimum_growth);
    if minimum_length < 0 {
        return Err(native_throwable_sdk::out_of_memory_message(Some(
            &format!("Required array length {old_length} + {minimum_growth} is too large").to_utf16_vec())));
    }
    Ok(if minimum_length <= SOFT_MAX_ARRAY_LENGTH { SOFT_MAX_ARRAY_LENGTH } else { minimum_length })
}
