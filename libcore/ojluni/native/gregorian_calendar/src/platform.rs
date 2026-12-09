// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Same original Gregorian state, reached directly by Calendar inside CoreOj.
//! inner / owned member / the one original boxed Mutex<GregorianCalendar> / owner end.
//! zone / original inner member / original retained TimeZone / replacement or calendar end.
//! No SDK/C client or copied field/date algorithm is used on this platform path.
use super::{GregorianCalendar, Mutex, TimeZone, Zone};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Typed ownership of the exact Gregorian allocation used by the original factory.
pub struct PlatformCalendar(Box<Mutex<GregorianCalendar>>);
impl PlatformCalendar {
    /// Original constructor after Calendar selected the zone, week data and time.
    /// # Safety
    /// zone is a live original TimeZone handle, borrowed throughout this call.
    pub unsafe fn with_borrowed_zone_time_and_week(
        zone: *const c_void,
        time: i64,
        week: [i32; 2],
    ) -> Self {
        Self::with_zone_time_and_week(unsafe { TimeZone::retain_borrowed(zone) }, time, week)
    }
    /// Constructs the same GregorianCalendar with its typed original zone.
    pub fn with_zone_time_and_week(zone: TimeZone, time: i64, week: [i32; 2]) -> Self {
        Self(super::new_calendar(Zone(zone), time, week))
    }
    /// Original setTimeInMillis body, discarding pending stamps.
    pub fn set_time_in_millis(&self, time: i64) {
        self.0.lock().set_time(time);
    }
    /// Same original ordered pending clock setters.
    pub fn set_clock_fields(&self, fields: [i32; 4]) {
        self.0.lock().set_clock(fields);
    }
    /// Same original local-day addition body.
    pub fn add_days(&self, days: i32) {
        self.0.lock().add_days(days);
    }
    /// Same original pending next-day and clock edits.
    pub fn next_day_clock(&self, fields: [i32; 4]) {
        self.0.lock().next_day_clock(fields);
    }
    /// Same original pending hour edit.
    pub fn set_hour_of_day(&self, hour: i32) {
        self.0.lock().set_hour(hour);
    }
    /// Original completion followed by the time field read.
    pub fn time_in_millis(&self) -> i64 {
        let mut value = self.0.lock();
        value.complete();
        value.time
    }
    /// Same original six date/clock fields.
    pub fn date_and_clock_fields(&self) -> [i32; 6] {
        self.0.lock().date_and_clock_fields()
    }
    /// Same original two year/day fields.
    pub fn year_and_day_of_year(&self) -> [i32; 2] {
        self.0.lock().year_and_day_of_year()
    }
    /// Same original clear then set(YEAR).
    pub fn clear_and_set_year(&self, year: i32) {
        self.0.lock().clear_and_set_year(year);
    }
    /// Same selected original zone, retained before the short field loan ends.
    pub fn time_zone(&self) -> TimeZone {
        self.0.lock().zone.0.clone()
    }
    /// Current zone ID; no calendar data loan spans the external zone read.
    pub fn zone_id(&self) -> String {
        self.time_zone().id()
    }
    /// Same original local weekday computation.
    pub fn day_of_week(&self) -> i32 {
        self.0.lock().day_of_week()
    }
    /// Original zone replacement and field invalidation, retiring the old zone outside the loan.
    pub fn set_time_zone(&self, zone: &TimeZone) {
        let previous = self.0.lock().replace_zone(Zone(zone.clone()));
        drop(previous);
    }
    /// # Safety
    /// zone is a live original TimeZone reference until the retain completes.
    pub unsafe fn set_time_zone_raw(&self, zone: *const c_void) {
        let zone = unsafe { Zone::retain_borrowed(zone) };
        let previous = self.0.lock().replace_zone(zone);
        drop(previous);
    }
    /// Original reached pending field assignment.
    pub fn set_field(&self, field: i32, value: i32) -> Result<(), CallbackFailure> {
        let field = super::reached_field(field)?;
        self.0.lock().set_field(field, value);
        Ok(())
    }
    /// Original reached get, completing the same object.
    pub fn field(&self, field: i32) -> Result<i32, CallbackFailure> {
        let field = super::reached_read_field(field)?;
        let value = self.0.lock().field(field);
        Ok(value)
    }
    /// Original add's zero short circuit and same state/zone algorithm.
    pub fn add_field(&self, field: i32, amount: i32) -> Result<(), CallbackFailure> {
        if amount == 0 {
            return Ok(());
        }
        let field = if field == 10 {
            10
        } else {
            super::reached_field(field)?
        };
        self.0.lock().add_field(field, amount);
        Ok(())
    }
    /// Same clone-only normalization used by original getActualMaximum.
    pub fn actual_maximum(&self, field: i32) -> Result<i32, CallbackFailure> {
        let field = super::reached_field(field)?;
        let value = self.0.lock().maximum_field(field);
        value.ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "GregorianCalendar maximum is outside the issued Time consumer",
            ))
        })
    }
    /// Right then left clone-only normalization, without overlapping field loans.
    pub fn compare_to(&self, other: &Self) -> i32 {
        let right = other.0.lock().millis_without_changing_fields();
        let left = self.0.lock().millis_without_changing_fields();
        match left.cmp(&right) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }
}
