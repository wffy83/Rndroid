// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Pure Math SDK; the algorithm is owned by the one CoreOj producer.
#![cfg_attr(not(native_framework_libcore), no_std)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_math_sdk;

extern "C" {
    fn native_java_math_scalb_float(value: f32, scale: i32) -> f32;
    fn native_java_math_round_float(value: f32) -> i32;
    fn native_java_math_min_float(a: f32, b: f32) -> f32;
    fn native_java_math_max_float(a: f32, b: f32) -> f32;
    fn native_java_math_min_int(a: i32, b: i32) -> i32;
    fn native_java_math_max_int(a: i32, b: i32) -> i32;
    fn native_java_math_max_long(a: i64, b: i64) -> i64;
    fn native_java_math_pow(base: f64, exponent: f64) -> f64;
    fn native_java_math_hypot(x: f64, y: f64) -> f64;
    fn native_java_math_floor(value: f64) -> f64;
    fn native_java_math_abs_float(value: f32) -> f32;
    fn native_java_math_sqrt(value: f64) -> f64;
    fn native_java_math_ceil(value: f64) -> f64;
    fn native_java_math_round_double(value: f64) -> i64;
    fn native_java_math_cos(value: f64) -> f64;
    fn native_java_math_sin(value: f64) -> f64;
    fn native_java_math_tan(value: f64) -> f64;
    fn native_java_math_atan2(y: f64, x: f64) -> f64;
    fn native_java_math_to_radians(degrees: f64) -> f64;
    fn native_java_math_abs_double(value: f64) -> f64;
}

/// Same original float scalb producer, preserving double-product rounding.
pub fn scalb_float(value: f32, scale: i32) -> f32 {
    unsafe { native_java_math_scalb_float(value, scale) }
}

/// Original Math.round(float), without APP-local arithmetic or another owner.
pub fn round_float(value: f32) -> i32 { unsafe { native_java_math_round_float(value) } }

/// Same original Math.min owner, including NaN and signed-zero semantics.
pub fn min_float(a: f32, b: f32) -> f32 { unsafe { native_java_math_min_float(a, b) } }
/// Same original Math.max owner, including NaN and signed-zero semantics.
pub fn max_float(a: f32, b: f32) -> f32 { unsafe { native_java_math_max_float(a, b) } }
/// Original int overload, sharing the same CoreOj producer.
pub fn min_int(a: i32, b: i32) -> i32 { unsafe { native_java_math_min_int(a, b) } }
/// Original int overload, without float conversion.
pub fn max_int(a: i32, b: i32) -> i32 { unsafe { native_java_math_max_int(a, b) } }
/// Original long overload; ShortcutCachingLogic does not narrow timestamps.
pub fn max_long(a: i64, b: i64) -> i64 { unsafe { native_java_math_max_long(a,b) } }
/// Same Android Math libm pow, not an APP duplicate or StrictMath replacement.
pub fn pow(base: f64, exponent: f64) -> f64 { unsafe { native_java_math_pow(base, exponent) } }
/// Same Android Math libm hypot, without an APP-local distance approximation.
pub fn hypot(x: f64, y: f64) -> f64 { unsafe { native_java_math_hypot(x, y) } }
/// Same Android Math.floor owner; no APP-local pixel-rounding substitute.
pub fn floor(value: f64) -> f64 { unsafe { native_java_math_floor(value) } }
/// Same original Math.abs(float), including its NaN and signed-zero behavior.
pub fn abs_float(value: f32) -> f32 { unsafe { native_java_math_abs_float(value) } }
/// Same Android Math.sqrt producer, not an APP local floating-point intrinsic.
pub fn sqrt(value: f64) -> f64 { unsafe { native_java_math_sqrt(value) } }
/// Same Android Math.ceil producer, retaining its special values and signed zero.
pub fn ceil(value: f64) -> f64 { unsafe { native_java_math_ceil(value) } }
/// Original double round overload, without an intervening float conversion.
pub fn round_double(value: f64) -> i64 { unsafe { native_java_math_round_double(value) } }
/// Same Android Math.cos producer, not StrictMath or an APP-local algorithm.
pub fn cos(value: f64) -> f64 { unsafe { native_java_math_cos(value) } }
/// Same Android Math.sin producer.
pub fn sin(value: f64) -> f64 { unsafe { native_java_math_sin(value) } }
/// Same Android Math.tan producer.
pub fn tan(value: f64) -> f64 { unsafe { native_java_math_tan(value) } }
/// Same Android Math.atan2, preserving the original argument order.
pub fn atan2(y: f64, x: f64) -> f64 { unsafe { native_java_math_atan2(y, x) } }
/// Same original degree conversion operation order in CoreOj.
pub fn to_radians(degrees: f64) -> f64 { unsafe { native_java_math_to_radians(degrees) } }
/// Same original Math.abs(double), without an APP-local numeric substitute.
pub fn abs_double(value: f64) -> f64 { unsafe { native_java_math_abs_double(value) } }
