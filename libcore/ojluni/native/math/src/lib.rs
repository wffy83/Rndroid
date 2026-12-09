// Copyright (C) 1996, 2020, Oracle and/or its affiliates.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Selected original java.lang.Math value operation, owned once by CoreOj.
#![cfg_attr(not(native_framework_libcore), no_std)]
#![deny(missing_docs)]

// Existing Android libc libm entry points, exactly those called by this tree's
// Math.c Math_pow / Math_hypot CriticalNative implementations. StrictMath's
// distinct ieee_pow/ieee_hypot path is deliberately not used for Math.

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_math;

#[link(name = "m")]
extern "C" {
    #[link_name = "pow"]
    fn libm_pow(base: f64, exponent: f64) -> f64;
    #[link_name = "exp"]
    fn libm_exp(value: f64) -> f64;
    #[link_name = "hypot"]
    fn libm_hypot(x: f64, y: f64) -> f64;
    #[link_name = "floor"]
    fn libm_floor(value: f64) -> f64;
    #[link_name = "sqrt"]
    fn libm_sqrt(value: f64) -> f64;
    #[link_name = "ceil"]
    fn libm_ceil(value: f64) -> f64;
    #[link_name = "cos"]
    fn libm_cos(value: f64) -> f64;
    #[link_name = "sin"]
    fn libm_sin(value: f64) -> f64;
    #[link_name = "tan"]
    fn libm_tan(value: f64) -> f64;
    #[link_name = "atan2"]
    fn libm_atan2(y: f64, x: f64) -> f64;
}

/// Original Math.min(float,float), including NaN payload precedence and -0.0.
pub fn min_float(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && b.to_bits() == 0x8000_0000 { return b; }
    if a <= b { a } else { b }
}

/// Original Math.max(float,float), including NaN payload precedence and +0.0.
pub fn max_float(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && a.to_bits() == 0x8000_0000 { return b; }
    if a >= b { a } else { b }
}

/// Original float scalb: clamp to +/-278, then one exact double multiply
/// before the final float rounding. It is not an APP backoff approximation.
pub fn scalb_float(value: f32, scale: i32) -> f32 {
    let scale = scale.min(278).max(-278);
    let power = f64::from_bits((((i64::from(scale) + 1023) << 52) as u64)
        & 0x7ff0_0000_0000_0000);
    ((value as f64) * power) as f32
}

/// Original Math.scalb(float,int) in the same shared CoreOj Math owner.
// API: M:java.lang.Math#scalb(float,int)
#[no_mangle]
pub extern "C" fn native_java_math_scalb_float(value: f32, scale: i32) -> f32 {
    scalb_float(value, scale)
}

/// Original signed int overload, used by the real InstanceId constructors.
// API: M:java.lang.Math#min(int,int)
#[no_mangle]
pub extern "C" fn native_java_math_min_int(a: i32, b: i32) -> i32 { if a <= b { a } else { b } }
/// Original signed int overload, without narrowing through float.
// API: M:java.lang.Math#max(int,int)
#[no_mangle]
pub extern "C" fn native_java_math_max_int(a: i32, b: i32) -> i32 { if a >= b { a } else { b } }

/// Original Math.max(long,long) comparison, owned by the same CoreOj Math.
// API: M:java.lang.Math#max(long,long)
#[no_mangle]
pub extern "C" fn native_java_math_max_long(a: i64, b: i64) -> i64 {
    if a >= b { a } else { b }
}

/// Android Math's actual libm pow, not the commented-out StrictMath delegate.
pub fn pow(base: f64, exponent: f64) -> f64 { unsafe { libm_pow(base, exponent) } }

/// Original Android Math_exp CriticalNative implementation uses the same libm exp.
pub fn exp(value: f64) -> f64 { unsafe { libm_exp(value) } }
/// Original Math.max(double,double), including first NaN and signed zero.
pub fn max_double(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && a.to_bits() == 0x8000_0000_0000_0000 { return b; }
    if a >= b { a } else { b }
}
/// Original Math.signum(float): preserve zero/NaN; otherwise copy the sign onto one.
pub fn signum_float(value: f32) -> f32 {
    if value == 0.0 || value.is_nan() { value }
    else { f32::from_bits(0x3f80_0000 | (value.to_bits() & 0x8000_0000)) }
}


/// Android Math's actual libm hypot, without an APP-local distance algorithm.
pub fn hypot(x: f64, y: f64) -> f64 { unsafe { libm_hypot(x, y) } }

/// Original Math.floor's Android Math.c libm implementation.
pub fn floor(value: f64) -> f64 { unsafe { libm_floor(value) } }

/// Android Math.sqrt's actual Math.c/libm implementation.
pub fn sqrt(value: f64) -> f64 { unsafe { libm_sqrt(value) } }

/// Android Math.ceil's actual Math.c/libm implementation.
pub fn ceil(value: f64) -> f64 { unsafe { libm_ceil(value) } }

/// Android Math.abs(float) clears only the sign bit, including for NaNs, as
/// explicitly required by this tree's Java implementation and ART intrinsic.
pub fn abs_float(value: f32) -> f32 { f32::from_bits(value.to_bits() & 0x7fff_ffff) }

/// Original Android Math.cos CriticalNative entry's libm implementation.
// API: M:java.lang.Math#cos(double)
#[no_mangle]
pub extern "C" fn native_java_math_cos(value: f64) -> f64 { unsafe { libm_cos(value) } }
/// Original Android Math.sin CriticalNative entry's libm implementation.
// API: M:java.lang.Math#sin(double)
#[no_mangle]
pub extern "C" fn native_java_math_sin(value: f64) -> f64 { unsafe { libm_sin(value) } }
/// Original Android Math.tan CriticalNative entry's libm implementation.
// API: M:java.lang.Math#tan(double)
#[no_mangle]
pub extern "C" fn native_java_math_tan(value: f64) -> f64 { unsafe { libm_tan(value) } }
/// Original Android Math.atan2(y,x); argument order is the original Math.c order.
// API: M:java.lang.Math#atan2(double,double)
#[no_mangle]
pub extern "C" fn native_java_math_atan2(y: f64, x: f64) -> f64 { unsafe { libm_atan2(y, x) } }
/// Original Math.toRadians Java multiplication by DEGREES_TO_RADIANS.
// API: M:java.lang.Math#toRadians(double)
#[no_mangle]
pub extern "C" fn native_java_math_to_radians(degrees: f64) -> f64 {
    degrees * 0.017453292519943295
}
/// Original Math.abs(double) sign-bit operation, including NaN sign/payloads.
// API: M:java.lang.Math#abs(double)
#[no_mangle]
pub extern "C" fn native_java_math_abs_double(value: f64) -> f64 {
    f64::from_bits(value.to_bits() & 0x7fff_ffff_ffff_ffff)
}

/// Original Math.min(float,float) API entry into its unique CoreOj owner.
// API: M:java.lang.Math#min(float,float)
#[no_mangle]
pub extern "C" fn native_java_math_min_float(a: f32, b: f32) -> f32 { min_float(a, b) }

/// Original Math.max(float,float) API entry into its unique CoreOj owner.
// API: M:java.lang.Math#max(float,float)
#[no_mangle]
pub extern "C" fn native_java_math_max_float(a: f32, b: f32) -> f32 { max_float(a, b) }

/// Original Math.pow(double,double) API entry, preserving Android's libm path.
// API: M:java.lang.Math#pow(double,double)
#[no_mangle]
pub extern "C" fn native_java_math_pow(base: f64, exponent: f64) -> f64 { pow(base, exponent) }

/// Original Math.hypot(double,double) API entry, preserving Android's libm path.
// API: M:java.lang.Math#hypot(double,double)
#[no_mangle]
pub extern "C" fn native_java_math_hypot(x: f64, y: f64) -> f64 { hypot(x, y) }

/// Original Math.floor(double), used by Launcher ResourceUtils pixel rounding.
// API: M:java.lang.Math#floor(double)
#[no_mangle]
pub extern "C" fn native_java_math_floor(value: f64) -> f64 { floor(value) }

/// Original Math.abs(float), used by the same ResourceUtils epsilon comparison.
// API: M:java.lang.Math#abs(float)
#[no_mangle]
pub extern "C" fn native_java_math_abs_float(value: f32) -> f32 { abs_float(value) }

/// Original Math.sqrt(double), used by DeviceProfile's normalized circle size.
// API: M:java.lang.Math#sqrt(double)
#[no_mangle]
pub extern "C" fn native_java_math_sqrt(value: f64) -> f64 { sqrt(value) }

/// Original Math.ceil(double), at the same DeviceProfile construction point.
// API: M:java.lang.Math#ceil(double)
#[no_mangle]
pub extern "C" fn native_java_math_ceil(value: f64) -> f64 { ceil(value) }

/// Original Math.round(float): nearest integer with ties toward positive
/// infinity, including Java's NaN and saturating floating-to-int conversion.
pub fn round_float(value: f32) -> i32 {
    let bits = value.to_bits();
    let biased_exponent = ((bits & 0x7f80_0000) >> 23) as i32;
    let shift = 149 - biased_exponent;
    if (shift & -32) == 0 {
        let mut significand = ((bits & 0x007f_ffff) | 0x0080_0000) as i32;
        if (bits as i32) < 0 { significand = -significand; }
        ((significand >> shift).wrapping_add(1)) >> 1
    } else {
        // Rust's defined saturating cast matches this Java conversion, including NaN=>0.
        value as i32
    }
}

/// Original Math.round(double), including exact half-plane rounding, NaN,
/// signed zero and saturating floating-to-long conversion. Platform Rust uses
/// CoreOj's same public owner root; no extra C ABI or Frame math copy is needed.
pub fn round_double(value: f64) -> i64 {
    let bits = value.to_bits();
    let biased_exponent = ((bits & 0x7ff0_0000_0000_0000) >> 52) as i32;
    let shift = 1074 - biased_exponent;
    if (shift & -64) == 0 {
        let mut significand = ((bits & 0x000f_ffff_ffff_ffff) | 0x0010_0000_0000_0000) as i64;
        if (bits as i64) < 0 { significand = -significand; }
        ((significand >> shift).wrapping_add(1)) >> 1
    } else {
        value as i64
    }
}

/// Original double overload, used after DeviceProfile's double Math.sqrt.
// API: M:java.lang.Math#round(double)
#[no_mangle]
pub extern "C" fn native_java_math_round_double(value: f64) -> i64 { round_double(value) }

/// Stateless public-API entry into this original Core Math implementation.
// API: M:java.lang.Math#round(float)
#[no_mangle]
pub extern "C" fn native_java_math_round_float(value: f32) -> i32 { round_float(value) }
