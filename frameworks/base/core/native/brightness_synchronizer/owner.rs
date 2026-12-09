// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BrightnessSynchronizer conversions and its DMS-owned synchronization state machine.
#![allow(missing_docs)]
mod synchronizer;
pub use synchronizer::BrightnessSynchronizer;
#[no_mangle]
pub extern "C" fn native_brightness_float_equals(a: f32, b: f32) -> bool {
    a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() < 0.001
}
#[no_mangle]
pub extern "C" fn native_brightness_float_to_int(value: f32) -> i32 {
    if native_brightness_float_equals(value, -1.0) { return 0; }
    if value.is_nan() { return -1; }
    // Original MathUtils.constrainedMap(1,255,0,1,value), with separate f32 operations.
    let amount = value.clamp(0.0, 1.0);
    let mapped = 1.0_f32 + 254.0_f32 * amount;
    // Exact Math.round on this finite [1,255] domain: do not round the addition in f32.
    (f64::from(mapped) + 0.5).floor() as i32
}

#[no_mangle]
pub extern "C" fn native_brightness_int_to_float(value: i32) -> f32 {
    if value == 0 { return -1.0; }
    if value == -1 { return f32::NAN; }
    ((value as f32 - 1.0) / 254.0).clamp(0.0, 1.0)
}
