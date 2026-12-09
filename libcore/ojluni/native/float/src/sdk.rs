// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK of the original shared Core Float primitive API.
/// Delegates Float.compare to the same Core owner, including canonical NaNs
/// and the original signed-zero bit ordering. No comparison lives in this SDK.
pub fn compare(first: f32, second: f32) -> i32 {
    extern "C" {
        fn native_java_float_sdk_compare(first: f32, second: f32) -> i32;
    }
    unsafe { native_java_float_sdk_compare(first, second) }
}
