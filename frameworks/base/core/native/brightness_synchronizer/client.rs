// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless client; conversion executes once in the original shared Framework component.

#[cfg(not(native_framework_libcore))]
extern crate self as native_brightness_conversion_client;

extern "C" {
    fn native_brightness_float_equals(a: f32, b: f32) -> bool;
    fn native_brightness_float_to_int(value: f32) -> i32;
    fn native_brightness_int_to_float(value: i32) -> f32;
}
/// Original tolerance, including NaN equality.
pub fn float_equals(a: f32, b: f32) -> bool { unsafe { native_brightness_float_equals(a, b) } }
/// Original OFF/invalid handling and constrained conversion.
pub fn float_to_int(value: f32) -> i32 { unsafe { native_brightness_float_to_int(value) } }
/// Original integer OFF/invalid and constrained float conversion.
pub fn int_to_float(value: i32) -> f32 { unsafe { native_brightness_int_to_float(value) } }
