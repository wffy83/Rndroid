// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.text.format.Time's reached Julian-day operation, owned once by Framework.
/// Original arithmetic, including Java long wrapping and negative floor adjustment.
pub fn get_julian_day(millis: i64, offset_seconds: i64) -> i32 {
    let adjusted = millis.wrapping_add(offset_seconds.wrapping_mul(1000));
    adjusted.div_euclid(86_400_000).wrapping_add(2_440_588) as i32
}
/// Original static API used by calendar-common's Time, with no second APP math owner.
// API: M:android.text.format.Time#getJulianDay(long,long)
#[no_mangle]
pub extern "C" fn native_text_format_time_get_julian_day(millis: i64, offset_seconds: i64) -> i32 {
    get_julian_day(millis, offset_seconds)
}
