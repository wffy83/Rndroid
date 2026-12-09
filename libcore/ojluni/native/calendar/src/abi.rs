// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calendar's default-input/clock-day path. Not the entire Calendar API or week-data constructor.
#![allow(missing_docs)]
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 Locale default; 2 TimeZone default; 3 ULocale mapping;
    /// 4 explicit TimeZone factory; 6 Locale fields.
    pub code: i32,
    pub detail: i32,
    pub auxiliary: i32,
    /// Borrowed original TimeZone default/ULocale result for codes 2/3.
    pub source: *const c_void,
    pub message: *const u8,
    pub message_length: usize,
    /// Same factory Throwable readout, borrowed until the immutable failed result retires.
    /// UNAVAILABLE preserves an opaque original outcome; phase codes never infer a class.
    pub original: native_throwable_print_abi::BorrowedException,
}
extern "C" {
    pub fn native_calendar_get_instance() -> *mut c_void;
    pub fn native_calendar_get_instance_for_locale(locale: *const c_void) -> *mut c_void;
    pub fn native_calendar_get_instance_for_zone(zone: *const c_void) -> *mut c_void;
    pub fn native_calendar_result_view(result: *const c_void, view: *mut View);
    /// Returns one retained original ZoneInfoDb cause, if present; release in that owner.
    pub fn native_calendar_result_zone_failure(result: *const c_void) -> *const c_void;
    pub fn native_calendar_set_time(result: *mut c_void, millis: i64);
    pub fn native_calendar_set_clock(result: *mut c_void, fields: *const i32);
    pub fn native_calendar_add_days(result: *mut c_void, days: i32);
    /// Original selected add(Calendar.HOUR, amount), with an owned failure result.
    pub fn native_calendar_add_hours(result: *mut c_void, amount: i32) -> *mut c_void;
    /// Original before(Calendar) on two retained same-version objects; success writes bool.
    pub fn native_calendar_before(result: *const c_void, other: *const c_void,
        output: *mut bool) -> *mut c_void;
    pub fn native_calendar_next_day_clock(result: *mut c_void, fields: *const i32);
    pub fn native_calendar_set_hour(result: *mut c_void, hour: i32);
    pub fn native_calendar_time(result: *mut c_void) -> i64;
    pub fn native_calendar_year_day(result: *mut c_void, fields: *mut i32);
    pub fn native_calendar_clear_set_year(result: *mut c_void, year: i32);
    pub fn native_calendar_zone_id(result: *const c_void, context: *mut c_void,
        value: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    /// Transfers one retained original TimeZone reference.
    pub fn native_calendar_get_zone(result: *const c_void) -> *const c_void;
    pub fn native_calendar_set_zone(result: *mut c_void, zone: *const c_void);
    pub fn native_calendar_date_clock(result: *mut c_void, fields: *mut i32);
    pub fn native_calendar_day_of_week(result: *mut c_void) -> i32;
    pub fn native_calendar_result_release(result: *mut c_void);
}
