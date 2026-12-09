// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/ScheduleCalendar.java
// Copyright (c) 2017 The Android Open Source Project

//! `android.service.notification.ScheduleCalendar` on the original libcore Calendar and
//! TimeZone owners. The ScheduleConditionProvider retains this mutable value per condition ID.

use crate::native_zen_mode_config::condition_ids::{self, ScheduleInfo};
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_calendar::{self as calendar_owner, SelectedCalendar as Calendar};
#[cfg(not(native_framework_libcore))]
use native_calendar_client::Calendar;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_time_zone::{DefaultFailure, TimeZone};
#[cfg(not(native_framework_libcore))]
use native_time_zone_client::TimeZone;
use crate::native_uri::StringUri;

/// A failure from the original condition parser, Calendar factory or independent default-zone
/// lookup. Each owner error remains typed and retains its original failure lease.
#[derive(Debug)]
pub enum Error {
    /// Invalid original Uri operation, before constructing a Calendar.
    ConditionId(String),
    /// Calendar.getInstance factory failure.
    #[cfg(native_framework_libcore)]
    Calendar(Box<calendar_owner::SelectedError>),
    /// Original reference-product Calendar.getInstance failure.
    #[cfg(not(native_framework_libcore))]
    Calendar(native_calendar_client::Error),
    /// The separate TimeZone.getDefault call after setSchedule failed.
    #[cfg(native_framework_libcore)]
    TimeZone(DefaultFailure),
    /// TimeZone.getDefault failure on the reference product.
    #[cfg(not(native_framework_libcore))]
    TimeZone(native_time_zone_client::DefaultError),
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConditionId(error) => write!(out, "{error}"),
            Self::Calendar(error) => write!(out, "{error}"),
            Self::TimeZone(error) => write!(out, "{error}"),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ConditionId(_) => None,
            #[cfg(native_framework_libcore)]
            Self::Calendar(error) => Some(error.as_ref()),
            #[cfg(not(native_framework_libcore))]
            Self::Calendar(error) => Some(error),
            Self::TimeZone(error) => Some(error),
        }
    }
}

/// One mutable original ScheduleCalendar, including its same Calendar object and the
/// TimeZone instance most recently passed to Calendar.setTimeZone.
pub struct ScheduleCalendar {
    days: Vec<i32>,
    calendar: Calendar,
    schedule: Option<ScheduleInfo>,
    zone: Option<TimeZone>,
}
impl ScheduleCalendar {
    /// ZenModeConfig.toScheduleCalendar: parse and reject an absent/empty day list before
    /// constructing Calendar, then setSchedule, then independently read/set default TimeZone.
    pub fn from_condition_id(id: Option<&StringUri>) -> Result<Option<Self>, Error> {
        let schedule = condition_ids::schedule(id).map_err(Error::ConditionId)?;
        let Some(schedule) = schedule.filter(|schedule|
            schedule.days.as_ref().map_or(false, |days| !days.is_empty())) else {
            return Ok(None);
        };
        let days = Vec::new();
        #[cfg(native_framework_libcore)]
        let calendar = calendar_owner::get_instance_owned()
            .map_err(|error| Error::Calendar(Box::new(error)))?;
        #[cfg(not(native_framework_libcore))]
        let calendar = Calendar::get_instance().map_err(Error::Calendar)?;
        let mut value = Self { days, calendar, schedule: None, zone: None };
        value.set_schedule(schedule);
        value.set_time_zone(TimeZone::get_default().map_err(Error::TimeZone)?);
        Ok(Some(value))
    }

    /// Original ScheduleInfo.equals ignores nextAlarm and compares days in their source order.
    /// An equivalent replacement leaves both the retained schedule and alarm time unchanged.
    pub fn set_schedule(&mut self, schedule: ScheduleInfo) {
        if self.schedule.as_ref().map_or(false, |old|
            old.days.as_deref().unwrap_or_default() ==
                schedule.days.as_deref().unwrap_or_default()
            && old.start_hour == schedule.start_hour
            && old.start_minute == schedule.start_minute
            && old.end_hour == schedule.end_hour
            && old.end_minute == schedule.end_minute
            && old.exit_at_alarm == schedule.exit_at_alarm) {
            return;
        }
        self.days.clear();
        if let Some(days) = schedule.days.as_deref() {
            for day in days {
                if !self.days.contains(day) { self.days.push(*day); }
            }
            // Integer.hashCode equals the signed value; ArraySet uses that hash order.
            self.days.sort_unstable();
        }
        self.schedule = Some(schedule);
    }

    /// Calendar.setTimeZone on the same Calendar, then keep the supplied object for its
    /// subsequent `getTimeZone().observesDaylightTime()` reads.
    pub fn set_time_zone(&mut self, zone: TimeZone) {
        self.calendar.set_time_zone(&zone);
        self.zone = Some(zone);
    }

    /// Original exitAtAlarm getter on the current ScheduleInfo.
    pub fn exit_at_alarm(&self) -> bool {
        self.schedule.as_ref().map_or(false, |schedule| schedule.exit_at_alarm)
    }

    /// ScheduleCalendar.maybeSetNextAlarm, including the 0-cancel and prior-past cases.
    pub fn maybe_set_next_alarm(&mut self, now: i64, next_alarm: i64) {
        let Some(schedule) = self.schedule.as_mut() else { return; };
        if !schedule.exit_at_alarm { return; }
        if next_alarm == 0 {
            schedule.next_alarm = 0;
        } else if next_alarm > now {
            schedule.next_alarm = next_alarm;
        } else if schedule.next_alarm < now {
            schedule.next_alarm = 0;
        }
    }

    /// Next start or end boundary, with the start's skipped-DST-hour adjustment only.
    pub fn next_change_time(&mut self, now: i64) -> i64 {
        let Some(schedule) = self.schedule.as_ref() else { return 0; };
        let (start_hour, start_minute, end_hour, end_minute) =
            (schedule.start_hour, schedule.start_minute, schedule.end_hour,
                schedule.end_minute);
        let start = self.next_time(now, start_hour, start_minute, true);
        let end = self.next_time(now, end_hour, end_minute, false);
        start.min(end)
    }

    /// True when this moment falls in either the current or preceding day's span.
    pub fn is_in_schedule(&mut self, time: i64) -> bool {
        let Some(schedule) = self.schedule.as_ref() else { return false; };
        if self.days.is_empty() { return false; }
        let (start_hour, start_minute, end_hour, end_minute) =
            (schedule.start_hour, schedule.start_minute, schedule.end_hour,
                schedule.end_minute);
        let start = self.closest_actual_time(time, start_hour, start_minute);
        let mut end = self.time(time, end_hour, end_minute);
        if end <= start { end = self.add_days(end, 1); }
        self.in_span(-1, time, start, end) || self.in_span(0, time, start, end)
    }

    /// Both the alarm and now must fall in the same scheduled span, at either day offset.
    pub fn is_alarm_in_schedule(&mut self, alarm: i64, now: i64) -> bool {
        let Some(schedule) = self.schedule.as_ref() else { return false; };
        if self.days.is_empty() { return false; }
        let (start_hour, start_minute, end_hour, end_minute) =
            (schedule.start_hour, schedule.start_minute, schedule.end_hour,
                schedule.end_minute);
        let start = self.closest_actual_time(alarm, start_hour, start_minute);
        let mut end = self.time(alarm, end_hour, end_minute);
        if end <= start { end = self.add_days(end, 1); }
        (self.in_span(-1, alarm, start, end) && self.in_span(-1, now, start, end))
            || (self.in_span(0, alarm, start, end) && self.in_span(0, now, start, end))
    }

    /// Original exit-at-alarm predicate, retaining nextAlarm until maybeSetNextAlarm changes it.
    pub fn should_exit_for_alarm(&mut self, time: i64) -> bool {
        let Some(schedule) = self.schedule.as_ref() else { return false; };
        let (exit_at_alarm, next_alarm) = (schedule.exit_at_alarm, schedule.next_alarm);
        exit_at_alarm && next_alarm != 0 && time >= next_alarm
            && self.is_alarm_in_schedule(next_alarm, time)
    }

    fn next_time(&mut self, now: i64, hour: i32, minute: i32, adjust: bool) -> i64 {
        let time = if adjust { self.closest_actual_time(now, hour, minute) }
            else { self.time(now, hour, minute) };
        if time <= now {
            let tomorrow = self.add_days(time, 1);
            if adjust { self.closest_actual_time(tomorrow, hour, minute) }
            else { self.time(tomorrow, hour, minute) }
        } else { time }
    }

    fn time(&mut self, millis: i64, hour: i32, minute: i32) -> i64 {
        self.calendar.set_time_in_millis(millis);
        self.calendar.set_clock_fields([hour, minute, 0, 0]);
        self.calendar.time_in_millis()
    }

    fn add_days(&mut self, millis: i64, days: i32) -> i64 {
        self.calendar.set_time_in_millis(millis);
        self.calendar.add_days(days);
        self.calendar.time_in_millis()
    }

    fn day_of_week(&mut self, millis: i64) -> i32 {
        self.calendar.set_time_in_millis(millis);
        self.calendar.day_of_week()
    }

    fn in_span(&mut self, days_offset: i32, time: i64, start: i64, end: i64) -> bool {
        let day = ((self.day_of_week(time) - 1) + days_offset % 7 + 7) % 7 + 1;
        let start = self.add_days(start, days_offset);
        let end = self.add_days(end, days_offset);
        self.days.contains(&day) && time >= start && time < end
    }

    /// ScheduleCalendar.getClosestActualTime preserves Calendar's lenient normalization and
    /// only moves a skipped DST hour to its first actual minute, as the original class does.
    pub fn closest_actual_time(&mut self, reference: i64, hour: i32, minute: i32) -> i64 {
        let result = self.time(reference, hour, minute);
        if !self.zone.as_ref().map_or(false, TimeZone::observes_daylight_time) {
            return result;
        }
        self.calendar.set_time_in_millis(result);
        let [actual_hour, actual_minute] = self.calendar.hour_and_minute();
        if actual_hour == hour + 1 && actual_minute == minute {
            self.time(reference, actual_hour, 0)
        } else { result }
    }
}
