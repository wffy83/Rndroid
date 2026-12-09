// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical calendar-common recurrence expansion. Date/time operations still use its
//! original Time facade and shared Calendar/TimeZone owners; this is the original RFC rule owner.
use crate::{error::{Error, Result}, event_recurrence::{self as rule, EventRecurrence},
    recurrence_set::RecurrenceSet, time::{self, Time, TIMEZONE_UTC}};
use std::{collections::BTreeSet, sync::Mutex};

const TAG: &str = "RecurrenceProcessor";
fn text(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn runtime(message: &str) -> Error { native_throwable_sdk::runtime_exception_message(Some(&text(message))).into() }
fn warning(message: &[u16]) -> Result<()> {
    native_log_output::warning_nullable(native_log_output::MAIN, Some(&text(TAG)), Some(message))?;
    Ok(())
}
fn context_message(prefix: &str, r: &EventRecurrence, start: i64, end: i64) -> Result<Vec<u16>> {
    let mut message = text(prefix); message.extend(r.to_string_utf16()?);
    message.extend(text(&format!(" rangeStart={start} rangeEnd={end}"))); Ok(message)
}
fn unsupported_set_pos(r: &EventRecurrence) -> Result<()> {
    if native_log_output::is_loggable(TAG, 2) {
        let mut message = text("BYSETPOS not supported with these rules: ");
        message.extend(r.to_string_utf16()?);
        native_log_output::verbose_nullable(native_log_output::MAIN, Some(&text(TAG)), Some(&message))?;
    }
    Ok(())
}
fn contains(values: &[i32], value: i32, mut maximum: i32) -> bool {
    for item in values {
        if *item > 0 { if *item == value { return true; } }
        else {
            // Original listContains cumulatively adjusts max, even for multiple negatives.
            maximum = maximum.wrapping_add(*item);
            if maximum == value { return true; }
        }
    }
    false
}
fn filter_monthly_set_pos(r: &EventRecurrence, instance: &Time) -> Result<bool> {
    let mut dotw = (instance.week_day()?.wrapping_sub(instance.day()?).wrapping_add(36)) % 7;
    let mask = r.by_day.active().iter().fold(0, |mask, day| mask | day);
    let maximum = instance.actual_maximum(time::MONTH_DAY)?;
    let mut days = Vec::new();
    for day in 1..=maximum {
        if mask & rule::SU.wrapping_shl(dotw as u32) != 0 { days.push(day); }
        dotw += 1; if dotw == 7 { dotw = 0; }
    }
    for index in r.by_set_pos.active().iter().rev().copied() {
        let slot = match index.cmp(&0) {
            std::cmp::Ordering::Greater => {
                if index > days.len() as i32 { continue; } index - 1
            }
            std::cmp::Ordering::Less => {
                let slot = days.len() as i32 + index;
                if slot < 0 { continue; } slot
            }
            std::cmp::Ordering::Equal => return Err(runtime("invalid bysetpos value")),
        };
        if days[slot as usize] == instance.day()? { return Ok(true); }
    }
    Ok(false)
}
fn filter(r: &EventRecurrence, iterator: &Time) -> Result<i32> {
    let freq = r.freq;
    if rule::MONTHLY >= freq && !r.by_month.active().is_empty()
        && !r.by_month.active().contains(&iterator.month()?.wrapping_add(1)) { return Ok(1); }
    if rule::WEEKLY >= freq && !r.by_week_no.active().is_empty()
        && !contains(r.by_week_no.active(), iterator.week_number()?, iterator.actual_maximum(time::WEEK_NUM)?) { return Ok(2); }
    if rule::DAILY >= freq {
        if !r.by_year_day.active().is_empty() && !contains(r.by_year_day.active(),
            iterator.year_day()?, iterator.actual_maximum(time::YEAR_DAY)?) { return Ok(3); }
        if !r.by_month_day.active().is_empty() && !contains(r.by_month_day.active(),
            iterator.day()?, iterator.actual_maximum(time::MONTH_DAY)?) { return Ok(4); }
        if !r.by_day.active().is_empty() {
            let day = rule::SU.wrapping_shl(iterator.week_day()? as u32);
            if !r.by_day.active().contains(&day) { return Ok(5); }
        }
    }
    if rule::HOURLY >= freq && !contains(r.by_hour.active(), iterator.hour()?, iterator.actual_maximum(time::HOUR)?) { return Ok(6); }
    if rule::MINUTELY >= freq && !contains(r.by_minute.active(), iterator.minute()?, iterator.actual_maximum(time::MINUTE)?) { return Ok(7); }
    if rule::SECONDLY >= freq && !contains(r.by_second.active(), iterator.second()?, iterator.actual_maximum(time::SECOND)?) { return Ok(8); }
    if !r.by_set_pos.active().is_empty() {
        if freq == rule::MONTHLY && !r.by_day.active().is_empty() {
            if r.by_day_num.active().iter().rev().any(|number| *number != 0) { unsupported_set_pos(r)?; }
            else if !filter_monthly_set_pos(r, iterator)? { return Ok(9); }
        } else { unsupported_set_pos(r)?; }
    }
    Ok(0)
}
fn use_by(freq: i32, by_freq: i32, list: &[i32]) -> bool { freq > by_freq && !list.is_empty() }

struct DayFields { days: i32, year: i32, month: i32 }
struct DaySet { time: Time, fields: Mutex<DayFields> }
impl DaySet {
    fn new() -> Result<Self> {
        Ok(Self { time: Time::new(Some(TIMEZONE_UTC))?,
            fields: Mutex::new(DayFields { days: 0, year: 0, month: 0 }) })
    }
    fn reset(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.year = 0; fields.month = -1;
    }
    fn get(&self, r: &EventRecurrence, iterator: &Time, mut day: i32) -> Result<bool> {
        let mut year = iterator.year()?; let mut month = iterator.month()?;
        let mut normalized = false;
        if !(1..=28).contains(&day) {
            self.time.set_date(day, month, year)?;
            unsafe_normalize(&self.time)?;
            year = self.time.year()?; month = self.time.month()?; day = self.time.day()?;
            normalized = true;
        }
        let changed = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.year != year || fields.month != month
        };
        if changed {
            if !normalized {
                self.time.set_date(day, month, year)?;
                unsafe_normalize(&self.time)?;
            }
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.year = year; fields.month = month;
            }
            let generated = Self::generate_days(&self.time, r)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).days = generated;
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).days
            & 1i32.wrapping_shl(day as u32) != 0)
    }
    fn generate_days(generated: &Time, r: &EventRecurrence) -> Result<i32> {
        let mut days = 0i32;
        let last = generated.actual_maximum(time::MONTH_DAY)?;
        if !r.by_day.active().is_empty() {
            let mut day = generated.day()?;
            while day >= 8 { day -= 7; }
            let weekday = generated.week_day()?;
            let first = if weekday >= day { weekday - day + 1 } else { weekday - day + 8 };
            for (day, number) in r.by_day.active().iter().zip(r.by_day_num.active()) {
                let mut j = rule::day_to_time(*day)? - first + 1;
                if j <= 0 { j += 7; }
                match (*number).cmp(&0) {
                    std::cmp::Ordering::Equal => {
                        while j <= last { days |= 1i32.wrapping_shl(j as u32); j += 7; }
                    }
                    std::cmp::Ordering::Greater => {
                        j += 7 * (*number - 1);
                        if j <= last { days |= 1i32.wrapping_shl(j as u32); }
                    }
                    std::cmp::Ordering::Less => {
                        while j <= last { j += 7; }
                        j += 7 * *number;
                        if j >= 1 { days |= 1i32.wrapping_shl(j as u32); }
                    }
                }
            }
        }
        if r.freq > rule::WEEKLY && !r.by_month_day.active().is_empty() {
            if r.by_day.active().is_empty() {
                for value in r.by_month_day.active() {
                    if *value >= 0 { days |= 1i32.wrapping_shl(*value as u32); }
                    else {
                        let j = last + *value + 1;
                        if j >= 1 && j <= last { days |= 1i32.wrapping_shl(j as u32); }
                    }
                }
            } else {
                for day in 1..=last {
                    if days & 1i32.wrapping_shl(day as u32) != 0 && !r.by_month_day.active().contains(&day) {
                        days &= !1i32.wrapping_shl(day as u32);
                    }
                }
            }
        }
        Ok(days)
    }
}

/// The original four reusable Time allocations and non-escaping StringBuilder scratch.
/// Storage locks are never held across Time, Locale, log or Throwable callbacks.
pub struct RecurrenceProcessor {
    iterator: Time,
    until: Time,
    string_builder: Mutex<Vec<u16>>,
    generated: Time,
    days: DaySet,
}
impl RecurrenceProcessor {
    /// Original field-initializer order. Scratch is never observed as a String or external
    /// builder; its original capacity/length operations remain at their original positions.
    pub fn new() -> Result<Self> {
        let iterator = Time::new(Some(TIMEZONE_UTC))?;
        let until = Time::new(Some(TIMEZONE_UTC))?;
        let mut scratch = Vec::new();
        scratch.try_reserve_exact(16).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let generated = Time::new(Some(TIMEZONE_UTC))?;
        let days = DaySet::new()?;
        Ok(Self { iterator, until, string_builder: Mutex::new(scratch), generated, days })
    }
    /// Original conservative latest recurrence, including UNTIL/RDATE early returns and
    /// the full expansion only when count, RDATE or a caller maximum requires it.
    pub fn last_occurrence(&self, start: &Time, maximum: Option<&Time>, set: &RecurrenceSet) -> Result<i64> {
        let mut last = -1; let mut has_count = false;
        if let Some(rules) = &set.rules {
            for r in rules {
                if r.count != 0 { has_count = true; }
                else if let Some(until) = &r.until {
                    self.iterator.parse(Some(until))?;
                    last = last.max(self.iterator.to_millis());
                }
            }
            if last != -1 {
                if let Some(dates) = &set.dates { for date in dates { if *date > last { last = *date; } } }
                if !has_count { return Ok(last); }
            }
        } else if let Some(dates) = &set.dates {
            if set.exclusions.is_none() && set.excluded_dates.is_none() {
                for date in dates { if *date > last { last = *date; } } return Ok(last);
            }
        }
        if has_count || set.dates.is_some() || maximum.is_some() {
            let dates = self.expand(start, set, start.to_millis(), maximum.map_or(-1, Time::to_millis))?;
            return Ok(dates.last().copied().unwrap_or(0));
        }
        Ok(-1)
    }
    /// Original expansion order RRULE→RDATE→EXRULE→EXDATE. The ordered set contains
    /// the same signed Long comparison keys, not UTC millis until final conversion.
    pub fn expand(&self, start: &Time, set: &RecurrenceSet, begin: i64, end: i64) -> Result<Vec<i64>> {
        let zone = start.timezone();
        self.iterator.clear(Some(&zone))?; self.generated.clear(Some(&zone))?;
        self.iterator.set_millis(begin)?;
        let begin = comparison_value(&self.iterator)?;
        let end = if end == -1 { i64::MAX } else {
            self.iterator.set_millis(end)?; comparison_value(&self.iterator)?
        };
        let mut dates = BTreeSet::new();
        if let Some(rules) = &set.rules { for r in rules { self.expand_rule(start, r, begin, end, true, &mut dates)?; } }
        if let Some(values) = &set.dates { for value in values {
            self.iterator.set_millis(*value)?; dates.insert(comparison_value(&self.iterator)?);
        } }
        if let Some(rules) = &set.exclusions { for r in rules { self.expand_rule(start, r, begin, end, false, &mut dates)?; } }
        if let Some(values) = &set.excluded_dates { for value in values {
            self.iterator.set_millis(*value)?; dates.remove(&comparison_value(&self.iterator)?);
        } }
        let mut output = Vec::new();
        for value in dates {
            set_comparison_value(&self.iterator, value)?;
            output.push(self.iterator.to_millis());
        }
        Ok(output)
    }
    fn expand_rule(&self, start: &Time, r: &EventRecurrence, begin: i64, end: i64,
        add: bool, out: &mut BTreeSet<i64>) -> Result<()> {
        unsafe_normalize(start)?;
        let start_value = comparison_value(start)?;
        let mut count = 0i32;
        let first_added = add && start_value >= begin && start_value < end;
        if first_added { out.insert(start_value); count += 1; }
        let result = self.expand_rule_body(start, start_value, r, (begin, end), add,
            (out, &mut count, first_added));
        if let Err(error) = &result {
            if error.is_date() { warning(&context_message("DateException with r=", r, begin, end)?)?; }
            else if error.is_runtime() { warning(&context_message("RuntimeException with r=", r, begin, end)?)?; }
        }
        result
    }
    fn expand_rule_body(&self, start: &Time, start_value: i64, r: &EventRecurrence,
        bounds: (i64, i64), add: bool, state: (&mut BTreeSet<i64>, &mut i32, bool)) -> Result<()> {
        // Only the existing private call frame is grouped: no new owner/state,
        // second output/count, allocation or Android argument evaluation is added.
        let (begin, end) = bounds;
        let (out, count, first_added) = state;
        self.days.reset();
        if end == i64::MAX && r.until.is_none() && r.count == 0 {
            return Err(Error::date(text("No range end provided for a recurrence that has no UNTIL or COUNT.")));
        }
        let mut amount = r.interval;
        let freq_field = match r.freq {
            rule::SECONDLY => time::SECOND, rule::MINUTELY => time::MINUTE, rule::HOURLY => time::HOUR,
            rule::DAILY => time::MONTH_DAY,
            rule::WEEKLY => { amount = 7i32.wrapping_mul(r.interval); if amount <= 0 { amount = 7; } time::MONTH_DAY },
            rule::MONTHLY => time::MONTH, rule::YEARLY => time::YEAR,
            _ => return Err(Error::date(text(&format!("bad freq={}", r.freq)))),
        };
        if amount <= 0 { amount = 1; }
        let use_month = use_by(r.freq, rule::MONTHLY, r.by_month.active());
        let use_days = r.freq >= rule::WEEKLY && (!r.by_day.active().is_empty() || !r.by_month_day.active().is_empty());
        let use_hour = use_by(r.freq, rule::HOURLY, r.by_hour.active());
        let use_minute = use_by(r.freq, rule::MINUTELY, r.by_minute.active());
        let use_second = use_by(r.freq, rule::SECONDLY, r.by_second.active());
        self.iterator.set_from(start)?;
        if freq_field == time::MONTH && use_days { self.iterator.set_day(1)?; }
        let until = if let Some(until) = &r.until {
            let mut value = until.clone(); if value.len() == 15 { value.push(90); }
            self.until.parse(Some(&value))?;
            self.until.switch_timezone(&start.timezone())?;
            comparison_value(&self.until)?
        } else { i64::MAX };
        // Only ensureCapacity(15)/setLength(15) ever use the constructor's capacity16.
        self.string_builder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resize(15, 0);
        let mut failsafe = 0;
        'events: loop {
            let previous = failsafe; failsafe += 1;
            if previous > 2000 {
                warning(&context_message("Recurrence processing stuck with r=", r, begin, end)?)?;
                break;
            }
            unsafe_normalize(&self.iterator)?;
            let year = self.iterator.year()?; let month = self.iterator.month()?.wrapping_add(1);
            let day = self.iterator.day()?; let hour = self.iterator.hour()?;
            let minute = self.iterator.minute()?; let second = self.iterator.second()?;
            self.generated.set_from(&self.iterator)?;
            let mut month_index = 0;
            loop {
                let month = (if use_month { r.by_month.active()[month_index] } else { month }) - 1;
                let mut day_index = 1;
                let mut last_day = 0;
                if use_days {
                    if r.freq == rule::WEEKLY {
                        let adjustment = (self.iterator.week_day()? - rule::day_to_time(r.wkst)? + 7) % 7;
                        day_index = self.iterator.day()? - adjustment; last_day = day_index + 6;
                    } else { last_day = self.generated.actual_maximum(time::MONTH_DAY)?; }
                }
                loop {
                    let generated_day = if use_days {
                        if !self.days.get(r, &self.iterator, day_index)? {
                            day_index += 1;
                            if day_index <= last_day { continue; } else { break; }
                        }
                        day_index
                    } else { day };
                    let mut hour_index = 0;
                    loop {
                        let hour = if use_hour { r.by_hour.active()[hour_index] } else { hour };
                        let mut minute_index = 0;
                        loop {
                            let minute = if use_minute { r.by_minute.active()[minute_index] } else { minute };
                            let mut second_index = 0;
                            loop {
                                let second = if use_second { r.by_second.active()[second_index] } else { second };
                                self.generated.set(second, minute, hour, generated_day, month, year)?;
                                unsafe_normalize(&self.generated)?;
                                let value = comparison_value(&self.generated)?;
                                if value >= start_value && filter(r, &self.generated)? == 0 {
                                    if !(value == start_value && first_added) { *count = count.wrapping_add(1); }
                                    if value > until || value >= end { break 'events; }
                                    if value >= begin { if add { out.insert(value); } else { out.remove(&value); } }
                                    if r.count > 0 && r.count == *count { break 'events; }
                                }
                                second_index += 1;
                                if !use_second || second_index >= r.by_second.active().len() { break; }
                            }
                            minute_index += 1;
                            if !use_minute || minute_index >= r.by_minute.active().len() { break; }
                        }
                        hour_index += 1;
                        if !use_hour || hour_index >= r.by_hour.active().len() { break; }
                    }
                    day_index += 1;
                    if !use_days || day_index > last_day { break; }
                }
                month_index += 1;
                if !use_month || month_index >= r.by_month.active().len() { break; }
            }
            let old_day = self.iterator.day()?;
            self.generated.set_from(&self.iterator)?;
            let mut n = 1i32;
            loop {
                self.iterator.add(freq_field, amount.wrapping_mul(n))?;
                unsafe_normalize(&self.iterator)?;
                if freq_field != time::YEAR && freq_field != time::MONTH { break; }
                if self.iterator.day()? == old_day { break; }
                n = n.wrapping_add(1);
                self.iterator.set_from(&self.generated)?;
            }
        }
        Ok(())
    }
}

fn leap(year: i32) -> bool { year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) }
fn year_length(year: i32) -> i32 { if leap(year) { 366 } else { 365 } }
const MONTH_LENGTHS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const PRECEDING: [i32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
fn month_length(year: i32, month: i32) -> i32 {
    let days = MONTH_LENGTHS[month as usize]; if days == 28 && leap(year) { 29 } else { days }
}
/// Original arithmetic normalization, including each ordered Time field store at the end.
/// This is the original recurrence algorithm, not an APP copy of Calendar's field authority.
pub fn unsafe_normalize(date: &Time) -> Result<()> {
    let mut second = date.second()?; let mut minute = date.minute()?; let mut hour = date.hour()?;
    let mut day = date.day()?; let mut month = date.month()?; let mut year = date.year()?;
    let minutes = (if second < 0 { second.wrapping_sub(59) } else { second }) / 60;
    second = second.wrapping_sub(minutes.wrapping_mul(60)); minute = minute.wrapping_add(minutes);
    let hours = (if minute < 0 { minute.wrapping_sub(59) } else { minute }) / 60;
    minute = minute.wrapping_sub(hours.wrapping_mul(60)); hour = hour.wrapping_add(hours);
    let days = (if hour < 0 { hour.wrapping_sub(23) } else { hour }) / 24;
    hour = hour.wrapping_sub(days.wrapping_mul(24)); day = day.wrapping_add(days);
    while day <= 0 {
        day = day.wrapping_add(year_length(if month > 1 { year } else { year.wrapping_sub(1) }));
        year = year.wrapping_sub(1);
    }
    if month < 0 {
        let years = (month.wrapping_add(1) / 12).wrapping_sub(1);
        year = year.wrapping_add(years); month = month.wrapping_sub(12i32.wrapping_mul(years));
    } else if month >= 12 {
        let years = month / 12; year = year.wrapping_add(years); month -= 12 * years;
    }
    loop {
        if month == 0 {
            let length = year_length(year);
            if day > length { year = year.wrapping_add(1); day -= length; }
        }
        let length = month_length(year, month);
        if day <= length { break; }
        day -= length; month += 1;
        if month >= 12 { month -= 12; year = year.wrapping_add(1); }
    }
    date.set_second(second)?; date.set_minute(minute)?; date.set_hour(hour)?;
    date.set_day(day)?; date.set_month(month)?; date.set_year(year)?;
    let mut week_year = year; let mut week_month = month;
    if week_month <= 1 { week_month += 12; week_year = week_year.wrapping_sub(1); }
    let weekday = day.wrapping_add((13 * week_month - 14) / 5).wrapping_add(week_year)
        .wrapping_add(week_year / 4).wrapping_sub(week_year / 100).wrapping_add(week_year / 400) % 7;
    date.set_week_day(weekday)?;
    let mut year_day = PRECEDING[month as usize] + day - 1;
    if month >= 2 && leap(year) { year_day += 1; }
    date.set_year_day(year_day)
}
fn comparison_value(date: &Time) -> Result<i64> {
    Ok((i64::from(date.year()?) << 26)
        .wrapping_add(i64::from(date.month()?.wrapping_shl(22)))
        .wrapping_add(i64::from(date.day()?.wrapping_shl(17)))
        .wrapping_add(i64::from(date.hour()?.wrapping_shl(12)))
        .wrapping_add(i64::from(date.minute()?.wrapping_shl(6)))
        .wrapping_add(i64::from(date.second()?)))
}
fn set_comparison_value(date: &Time, value: i64) -> Result<()> {
    date.set_year((value >> 26) as i32)?; date.set_month((value >> 22) as i32 & 0xf)?;
    date.set_day((value >> 17) as i32 & 0x1f)?; date.set_hour((value >> 12) as i32 & 0x1f)?;
    date.set_minute((value >> 6) as i32 & 0x3f)?; date.set_second(value as i32 & 0x3f)
}
