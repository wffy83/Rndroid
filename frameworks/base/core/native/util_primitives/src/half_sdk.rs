// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Half.java
//   Copyright (C) 2016 The Android Open Source Project

//! Scalar Android Half SDK. No Java boxing or generic object ABI.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use super::half::*;
use std::ffi::c_void;
/// Scalar projection of the original Half API.
// API: C:android.util.Half#<init>(short), M:android.util.Half#valueOf(short), M:android.util.Half#halfValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_from_bits(value: u16) -> u16 {
    value
}
/// Scalar projection of the original Half API.
// API: C:android.util.Half#<init>(float), M:android.util.Half#valueOf(float), M:android.util.Half#toHalf(float)
#[no_mangle]
pub extern "C" fn native_half_sdk_from_float(value: f32) -> u16 {
    to_half(value)
}
/// Scalar projection of the original Half API.
// API: C:android.util.Half#<init>(double)
#[no_mangle]
pub extern "C" fn native_half_sdk_from_double(value: f64) -> u16 {
    to_half(value as f32)
}
/// Scalar projection of the original Half API.
// API: M:java.lang.Number#byteValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_byte_value(value: u16) -> i8 {
    Half::from_bits(value).byte_value()
}
/// Scalar projection of the original Half API.
// API: M:java.lang.Number#shortValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_short_value(value: u16) -> i16 {
    Half::from_bits(value).short_value()
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#intValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_int_value(value: u16) -> i32 {
    Half::from_bits(value).int_value()
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#longValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_long_value(value: u16) -> i64 {
    Half::from_bits(value).long_value()
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#doubleValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_double_value(value: u16) -> f64 {
    Half::from_bits(value).double_value()
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#toFloat(short), M:android.util.Half#floatValue()
#[no_mangle]
pub extern "C" fn native_half_sdk_to_float(value: u16) -> f32 {
    to_float(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#halfToShortBits(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_half_to_short_bits(value: u16) -> u16 {
    half_to_short_bits(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#halfToIntBits(short), M:android.util.Half#hashCode(short), M:java.lang.Object#hashCode()
#[no_mangle]
pub extern "C" fn native_half_sdk_half_to_int_bits(value: u16) -> i32 {
    half_to_int_bits(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#halfToRawIntBits(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_half_to_raw_int_bits(value: u16) -> i32 {
    half_to_raw_int_bits(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#intBitsToHalf(int)
#[no_mangle]
pub extern "C" fn native_half_sdk_int_bits_to_half(value: i32) -> u16 {
    int_bits_to_half(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#abs(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_abs(value: u16) -> u16 {
    abs(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#round(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_round(value: u16) -> u16 {
    round(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#ceil(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_ceil(value: u16) -> u16 {
    ceil(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#floor(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_floor(value: u16) -> u16 {
    floor(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#trunc(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_trunc(value: u16) -> u16 {
    trunc(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#getSign(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_get_sign(value: u16) -> i32 {
    get_sign(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#getExponent(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_get_exponent(value: u16) -> i32 {
    get_exponent(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#getSignificand(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_get_significand(value: u16) -> i32 {
    get_significand(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#isNaN(short), M:android.util.Half#isNaN()
#[no_mangle]
pub extern "C" fn native_half_sdk_is_nan(value: u16) -> bool {
    is_nan(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#isInfinite(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_is_infinite(value: u16) -> bool {
    is_infinite(value)
}
/// Scalar projection of the original Half API.
// API: M:android.util.Half#isNormalized(short)
#[no_mangle]
pub extern "C" fn native_half_sdk_is_normalized(value: u16) -> bool {
    is_normalized(value)
}
/// Original binary numeric operation.
// API: M:android.util.Half#copySign(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_copy_sign(x: u16, y: u16) -> u16 {
    copy_sign(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#min(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_min(x: u16, y: u16) -> u16 {
    min(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#max(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_max(x: u16, y: u16) -> u16 {
    max(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#less(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_less(x: u16, y: u16) -> bool {
    less(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#lessEquals(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_less_equals(x: u16, y: u16) -> bool {
    less_equals(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#greater(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_greater(x: u16, y: u16) -> bool {
    greater(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#greaterEquals(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_greater_equals(x: u16, y: u16) -> bool {
    greater_equals(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#equals(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_equals(x: u16, y: u16) -> bool {
    equals(x, y)
}
/// Original binary numeric operation.
// API: M:android.util.Half#compare(short,short)
#[no_mangle]
pub extern "C" fn native_half_sdk_compare(x: u16, y: u16) -> i32 {
    compare(x, y)
}
/// Original value equality after caller type dispatch; false for null/non-Half.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub extern "C" fn native_half_sdk_value_equals(x: u16, y: u16, is_half: bool) -> bool {
    is_half && half_to_int_bits(x) == half_to_int_bits(y)
}
/// Nullable compareTo argument, carrying the original NullPointer error.
/// # Safety
/// output is writable; an error is an owned CF, released through the existing CF SDK.
// API: M:android.util.Half#compareTo(android.util.Half)
#[no_mangle]
pub unsafe extern "C" fn native_half_sdk_compare_to(
    x: u16,
    y: u16,
    present: bool,
    output: *mut i32,
) -> *mut c_void {
    if !present {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    }
    output.write(compare(x, y));
    std::ptr::null_mut()
}
/// String constructor, valueOf(String) and parseHalf share one actual parser.
/// # Safety
/// Present input spans length units until return. output is written only on
/// success. A returned non-null CF is uniquely owned by the caller.
// API: C:android.util.Half#<init>(String), M:android.util.Half#valueOf(String), M:android.util.Half#parseHalf(String)
#[no_mangle]
pub unsafe extern "C" fn native_half_sdk_parse(
    input: *const u16,
    length: usize,
    present: bool,
    output: *mut u16,
) -> *mut c_void {
    let input = if !present {
        None
    } else if length == 0 {
        Some(&[][..])
    } else {
        Some(std::slice::from_raw_parts(input, length))
    };
    match parse_half(input) {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
/// Original decimal result. written reports the required UTF-16 length; text
/// is copied only when capacity suffices. No output is retained or transferred.
/// # Safety
/// written is writable; output spans capacity writable units (null only if zero).
/// A non-null returned CF is uniquely owned and released through the existing SDK.
// API: M:android.util.Half#toString(short), M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_half_sdk_to_string(
    value: u16,
    output: *mut u16,
    capacity: usize,
    written: *mut usize,
) -> *mut c_void {
    match string_value(value) {
        Ok(text) => {
            written.write(text.len());
            if capacity >= text.len() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
            }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
/// Original hex result with the same caller-owned UTF-16 buffer protocol.
/// # Safety
/// written is writable; output spans capacity writable units (null only if zero).
// API: M:android.util.Half#toHexString(short)
#[no_mangle]
pub unsafe extern "C" fn native_half_sdk_to_hex_string(
    value: u16,
    output: *mut u16,
    capacity: usize,
    written: *mut usize,
) {
    let mut storage = [0_u8; 16];
    let length = native_core_libart::native_fp16::format_hex(value, &mut storage);
    written.write(length);
    if capacity >= length {
        for (index, byte) in storage[..length].iter().enumerate() {
            output.add(index).write(u16::from(*byte));
        }
    }
}
