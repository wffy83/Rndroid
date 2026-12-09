// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the original Framework Time static calculation.
/// Original deprecated API; no client-side timezone/default/calendar state is constructed.
pub fn get_julian_day(millis: i64, offset_seconds: i64) -> i32 {
    extern "C" { fn native_text_format_time_get_julian_day(millis: i64, offset_seconds: i64) -> i32; }
    unsafe { native_text_format_time_get_julian_day(millis, offset_seconds) }
}
