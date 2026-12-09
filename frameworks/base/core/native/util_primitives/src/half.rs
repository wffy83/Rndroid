// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Half.java
//   Copyright (C) 2016 The Android Open Source Project

//! Complete core/java/android/util/Half.java. Java Number/Comparable/Object
//! representation folds into an immutable native binary16 value, with the
//! original numeric conversions, canonical value equality/hash and ordering.
//! FP16 algorithms are shared from core-libart; decimal text and parsing from
//! core-oj. No algorithm, cache or Core state is copied into Framework or APPs.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
/// Original Half.round is FP16.rint, not Math.round.
pub use fp16::rint as round;
pub use fp16::{
    ceil, compare, equals, floor, greater, greater_equals, is_infinite, is_nan, is_normalized,
    less, less_equals, max, min, to_float, to_half, trunc, EPSILON, LOWEST_VALUE, MAX_EXPONENT,
    MAX_VALUE, MIN_EXPONENT, MIN_NORMAL, MIN_VALUE, NAN, NEGATIVE_INFINITY, NEGATIVE_ZERO,
    POSITIVE_INFINITY, POSITIVE_ZERO, SIZE,
};
use native_core_libart::native_fp16 as fp16;
use native_handler_runtime::CallbackFailure;
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Holding table: only an owned u16, no reference fields or GC edges. Incoming
/// UTF-16 is borrowed until parse returns; Core-produced text is transferred as
/// immutable Arc<Vec<u16>> and released on the caller's last drop. No callbacks,
/// threads, locks or retained input. Construction has no object identity slot.
#[derive(Clone, Copy, Debug)]
pub struct Half(u16);
impl Half {
    /// Original short constructor/valueOf(short); preserve every raw bit.
    pub const fn from_bits(value: u16) -> Self {
        Self(value)
    }
    /// Original float constructor/valueOf(float).
    pub fn from_float(value: f32) -> Self {
        Self(to_half(value))
    }
    /// Original double constructor first narrows to float (double rounding).
    pub fn from_double(value: f64) -> Self {
        Self::from_float(value as f32)
    }
    /// Original String constructor/valueOf(String).
    pub fn parse(value: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        parse_half(value).map(Self)
    }
    /// Original raw halfValue.
    pub const fn half_value(self) -> u16 {
        self.0
    }
    /// Java narrows float to int with saturation, then int to byte by truncation.
    pub fn byte_value(self) -> i8 {
        self.int_value() as i8
    }
    /// Java narrows float to int before the low 16 bits are reinterpreted.
    pub fn short_value(self) -> i16 {
        self.int_value() as i16
    }
    /// Original float-to-int truncation, NaN zero, infinity saturation.
    pub fn int_value(self) -> i32 {
        to_float(self.0) as i32
    }
    /// Original float-to-long truncation and saturation.
    pub fn long_value(self) -> i64 {
        to_float(self.0) as i64
    }
    /// Original floatValue.
    pub fn float_value(self) -> f32 {
        to_float(self.0)
    }
    /// Original float widening, not direct binary16-to-double arithmetic.
    pub fn double_value(self) -> f64 {
        f64::from(self.float_value())
    }
    /// Original instance NaN predicate.
    pub fn is_nan(self) -> bool {
        is_nan(self.0)
    }
    /// Null/non-Half is resolved by the caller's real type dispatch as None.
    pub fn equals(self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self == *other)
    }
    /// Original Android value hash.
    pub fn hash_code(self) -> i32 {
        hash_code(self.0)
    }
    /// Original compareTo, including the null-argument failure.
    pub fn compare_to(self, other: Option<&Self>) -> Result<i32, CallbackFailure> {
        Ok(compare(
            self.0,
            other
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .0,
        ))
    }
    /// Original instance toString.
    pub fn string_value(self) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        string_value(self.0)
    }
}
impl PartialEq for Half {
    fn eq(&self, other: &Self) -> bool {
        half_to_int_bits(self.0) == half_to_int_bits(other.0)
    }
}
impl Eq for Half {}
impl Hash for Half {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_code().hash(state);
    }
}
impl PartialOrd for Half {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Half {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        compare(self.0, other.0).cmp(&0)
    }
}
/// Canonical short bits.
pub fn half_to_short_bits(h: u16) -> u16 {
    if is_nan(h) {
        NAN
    } else {
        h
    }
}
/// Canonical unsigned bits as an Android int.
pub fn half_to_int_bits(h: u16) -> i32 {
    i32::from(half_to_short_bits(h))
}
/// Raw unsigned bits as an Android int.
pub fn half_to_raw_int_bits(h: u16) -> i32 {
    i32::from(h)
}
/// Ignore the high 16 bits.
pub fn int_bits_to_half(bits: i32) -> u16 {
    bits as u16
}
/// Preserve all magnitude/payload bits with the specified raw sign.
pub fn copy_sign(magnitude: u16, sign: u16) -> u16 {
    (sign & fp16::SIGN_MASK) | (magnitude & fp16::EXPONENT_SIGNIFICAND_MASK)
}
/// Clear only the sign bit, preserving NaN payloads.
pub fn abs(h: u16) -> u16 {
    h & fp16::EXPONENT_SIGNIFICAND_MASK
}
/// Original public static hashCode(short).
pub fn hash_code(h: u16) -> i32 {
    half_to_int_bits(h)
}
/// Original exponent, including -15 for subnormals/zero and 16 for NaN/infinity.
pub fn get_exponent(h: u16) -> i32 {
    i32::from((h >> fp16::EXPONENT_SHIFT) & fp16::SHIFTED_EXPONENT_MASK) - fp16::EXPONENT_BIAS
}
/// Original raw significand.
pub fn get_significand(h: u16) -> i32 {
    i32::from(h & fp16::SIGNIFICAND_MASK)
}
/// Original sign, including signed zero and NaNs.
pub fn get_sign(h: u16) -> i32 {
    if h & fp16::SIGN_MASK == 0 {
        1
    } else {
        -1
    }
}
/// Original Float.parseFloat grammar/errors in the sole CoreOj owner.
pub fn parse_half(input: Option<&[u16]>) -> Result<u16, CallbackFailure> {
    native_core_oj::native_float_parse_sdk_owner::parse_float(input).map(to_half)
}
/// Original Float.toString(toFloat(h)), retaining CoreOj exceptional images.
pub fn string_value(h: u16) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    crate::native_java_float::string_value(to_float(h))
}

/// Original FP16 hex text with allocation errors mapped at the Half API boundary.
pub fn to_hex_string(h: u16) -> Result<String, CallbackFailure> {
    fp16::to_hex_string(h).map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
