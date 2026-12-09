// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Primitive bits/comparison and the original Range-required typed Float profile
//! from ojluni/src/main/java/java/lang/Float.java.

pub mod object;
pub use object::{string_value, Float};

/// Original Float.floatToIntBits: preserve non-NaN bits and canonicalize every NaN.
pub fn float_to_int_bits(value: f32) -> i32 {
    if value.is_nan() {
        0x7fc0_0000
    } else {
        value.to_bits() as i32
    }
}

/// Original numeric order, then Float.floatToIntBits' signed comparison:
/// all NaNs compare alike and after finite values; negative zero precedes zero.
pub fn compare(first: f32, second: f32) -> i32 {
    if first < second {
        return -1;
    }
    if first > second {
        return 1;
    }
    match float_to_int_bits(first).cmp(&float_to_int_bits(second)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}
/// Original static primitive API; no foreign callback or owned output.
// API: M:java.lang.Float#compare(float,float)
#[no_mangle]
pub extern "C" fn native_java_float_sdk_compare(first: f32, second: f32) -> i32 {
    compare(first, second)
}
