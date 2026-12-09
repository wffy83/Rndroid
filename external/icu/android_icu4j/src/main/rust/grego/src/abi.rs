// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICU Grego arithmetic boundary.
#![allow(missing_docs)]
extern "C" {
    pub fn native_icu_grego_month_length(year: i32, month: i32) -> i32;
    pub fn native_icu_grego_fields_day(year: i32, month: i32, day: i32) -> i64;
    pub fn native_icu_grego_time_fields(time: i64, fields: *mut i32);
}
