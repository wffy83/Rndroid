// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/RecurrenceRule.java
//   Copyright (C) 2017 The Android Open Source Project

//! Original `android.util.RecurrenceRule` immutable value and eager restore conversion.
#![allow(missing_docs)]

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::sync::Arc;

#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(dead_code)] // Parsed calendar fields remain in this owner for the later cycle iterator.
struct Zoned {
    instant_seconds: i64,
    nanos: u32,
    fixed_offset: i32,
    zone: Option<String>,
    local: NaiveDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // Parsed components remain in this owner for the later cycle iterator.
struct Period {
    years: i32,
    months: i32,
    days: i32,
}

#[derive(Eq, PartialEq)]
#[allow(dead_code)] // Retained exactly for original RecurrenceRule identity and cycle consumers.
struct Rule {
    start: Option<Zoned>,
    end: Option<Zoned>,
    period: Option<Period>,
}

// The reached policy's P1M/Etc/UTC cycle is computed from the original start for each index,
// not by repeatedly adding a month to the previously clipped end of a short month.
fn monthly_boundary(start: &Zoned, months: i32, index: i32) -> Option<i64> {
    let local_seconds = start
        .instant_seconds
        .checked_add(i64::from(start.fixed_offset))?;
    let local = NaiveDateTime::from_timestamp_opt(local_seconds, start.nanos)?;
    let base = local.date();
    let absolute_month = i64::from(base.year())
        .checked_mul(12)?
        .checked_add(i64::from(base.month0()))?
        .checked_add(i64::from(months).checked_mul(i64::from(index))?)?;
    let year = i32::try_from(absolute_month.div_euclid(12)).ok()?;
    let month = u32::try_from(absolute_month.rem_euclid(12)).ok()? + 1;
    let first_next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year.checked_add(1)?, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    let last_day = first_next_month
        .checked_sub_signed(Duration::days(1))?
        .day();
    let clipped = base.day() > last_day;
    let date = NaiveDate::from_ymd_opt(year, month, base.day().min(last_day))?;
    let time = if clipped {
        // RecurrenceRule.roundBoundaryTime uses LocalTime.MAX for a clipped monthly day.
        NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999)?
    } else {
        local.time()
    };
    let boundary = date.and_time(time);
    boundary
        .timestamp()
        .checked_sub(i64::from(start.fixed_offset))?
        .checked_mul(1_000)?
        .checked_add(i64::from(boundary.timestamp_subsec_millis()))
}

fn first_monthly_cycle(rule: &Rule, now_millis: i64) -> Result<Option<(i64, i64)>, i32> {
    let start = rule.start.as_ref().ok_or(5)?;
    let period = rule.period.as_ref().ok_or(5)?;
    if matches!(start.zone.as_deref(), Some(zone) if zone != "Etc/UTC")
        || period.years != 0
        || period.days != 0
        || period.months <= 0
    {
        return Err(5);
    }
    let anchor = if let Some(end) = &rule.end {
        end.instant_seconds
            .checked_mul(1_000)
            .and_then(|value| value.checked_add(i64::from(end.nanos / 1_000_000)))
            .ok_or(6)?
    } else {
        now_millis
    };
    let anchor_local_seconds = anchor
        .div_euclid(1_000)
        .checked_add(i64::from(start.fixed_offset))
        .ok_or(6)?;
    let anchor_local = NaiveDateTime::from_timestamp_opt(
        anchor_local_seconds,
        (anchor.rem_euclid(1_000) as u32) * 1_000_000,
    )
    .ok_or(6)?;
    let start_local_seconds = start
        .instant_seconds
        .checked_add(i64::from(start.fixed_offset))
        .ok_or(6)?;
    let start_local =
        NaiveDateTime::from_timestamp_opt(start_local_seconds, start.nanos).ok_or(6)?;
    let month_delta = (i64::from(anchor_local.year()) - i64::from(start_local.year()))
        .checked_mul(12)
        .ok_or(6)?
        .checked_add(i64::from(anchor_local.month()) - i64::from(start_local.month()))
        .ok_or(6)?;
    let mut index =
        i32::try_from(month_delta.div_euclid(i64::from(period.months))).map_err(|_| 6)?;
    loop {
        let next = index.checked_add(1).ok_or(6)?;
        let boundary = monthly_boundary(start, period.months, next).ok_or(6)?;
        if anchor.div_euclid(1_000) > boundary.div_euclid(1_000) {
            index = next;
        } else {
            break;
        }
    }
    loop {
        let boundary = monthly_boundary(start, period.months, index).ok_or(6)?;
        if anchor.div_euclid(1_000) <= boundary.div_euclid(1_000) {
            index = index.checked_sub(1).ok_or(6)?;
        } else {
            let start_millis = start
                .instant_seconds
                .checked_mul(1_000)
                .ok_or(6)?
                .checked_add(i64::from(start.nanos / 1_000_000))
                .ok_or(6)?;
            if boundary.div_euclid(1_000) < start_millis.div_euclid(1_000) {
                return Ok(None);
            }
            let next =
                monthly_boundary(start, period.months, index.checked_add(1).ok_or(6)?).ok_or(6)?;
            return Ok(Some((boundary, next)));
        }
    }
}

fn zoned(value: Option<String>) -> Result<Option<Zoned>, i32> {
    let Some(value) = value else { return Ok(None) };
    let (date, zone) = if let Some(open) = value.find('[') {
        if !value.ends_with(']') || open + 2 >= value.len() {
            return Err(2);
        }
        (&value[..open], Some(&value[open + 1..value.len() - 1]))
    } else {
        (value.as_str(), None)
    };
    // ZonedDateTime.parse eagerly validates the offset and zone. The reached policy uses the
    // standard Etc/UTC zone. Until the shared ZoneId parser is paired, other bracketed zones
    // fail explicitly instead of being accepted as if they had fixed UTC rules.
    if let Some(zone) = zone {
        if zone != "Etc/UTC" || !date.ends_with('Z') {
            return Err(3);
        }
    }
    let time = DateTime::parse_from_rfc3339(date)
        .or_else(|_| {
            // ISO_ZONED_DATE_TIME accepts omitted seconds; chrono's RFC3339 parser does not.
            let boundary = date.find('Z').or_else(|| {
                date.char_indices()
                    .skip(11)
                    .find(|(_, ch)| *ch == '+' || *ch == '-')
                    .map(|(index, _)| index)
            });
            let Some(boundary) = boundary else { return DateTime::parse_from_rfc3339(date) };
            let mut normalized = date.to_owned();
            normalized.insert_str(boundary, ":00");
            DateTime::parse_from_rfc3339(&normalized)
        })
        .map_err(|_| 2)?;
    Ok(Some(Zoned {
        instant_seconds: time.timestamp(),
        nanos: time.timestamp_subsec_nanos(),
        fixed_offset: time.offset().local_minus_utc(),
        zone: zone.map(str::to_owned),
        local: time.naive_local(),
    }))
}

// RecurrenceRule.convertZonedDateTime delegates to java.time.ZonedDateTime.toString:
// LocalDateTime's shortest full representation, normalized ZoneOffset, then a region ID.
fn format_zoned(value: &Zoned) -> String {
    let local = value.local;
    let year = local.year();
    let date = if year < 0 && year > -1000 {
        format!(
            "-{year:04}-{:02}-{:02}",
            local.month(),
            local.day(),
            year = -year
        )
    } else if (0..1000).contains(&year) {
        format!("{year:04}-{:02}-{:02}", local.month(), local.day())
    } else if year > 9999 {
        format!("+{year}-{:02}-{:02}", local.month(), local.day())
    } else {
        format!("{year}-{:02}-{:02}", local.month(), local.day())
    };
    let mut result = format!("{date}T{:02}:{:02}", local.hour(), local.minute());
    let nanos = local.nanosecond();
    if local.second() != 0 || nanos != 0 {
        result.push_str(&format!(":{:02}", local.second()));
        if nanos != 0 {
            if nanos % 1_000_000 == 0 {
                result.push_str(&format!(".{:03}", nanos / 1_000_000));
            } else if nanos % 1_000 == 0 {
                result.push_str(&format!(".{:06}", nanos / 1_000));
            } else {
                result.push_str(&format!(".{nanos:09}"));
            }
        }
    }
    if value.fixed_offset == 0 {
        result.push('Z');
    } else {
        let seconds = value.fixed_offset.unsigned_abs();
        let sign = if value.fixed_offset < 0 { '-' } else { '+' };
        result.push_str(&format!(
            "{sign}{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60
        ));
        if seconds % 60 != 0 {
            result.push_str(&format!(":{:02}", seconds % 60));
        }
    }
    if let Some(zone) = &value.zone {
        result.push('[');
        result.push_str(zone);
        result.push(']');
    }
    result
}

// java.time.Period.toString emits nonzero components individually, or P0D for zero.
fn format_period(value: &Period) -> String {
    if value.years == 0 && value.months == 0 && value.days == 0 {
        return "P0D".to_owned();
    }
    let mut result = String::from("P");
    if value.years != 0 {
        result.push_str(&format!("{}Y", value.years));
    }
    if value.months != 0 {
        result.push_str(&format!("{}M", value.months));
    }
    if value.days != 0 {
        result.push_str(&format!("{}D", value.days));
    }
    result
}

fn period(value: Option<String>) -> Result<Option<Period>, i32> {
    let Some(value) = value else { return Ok(None) };
    let mut input = value.as_str();
    let sign = if let Some(rest) = input.strip_prefix('-') {
        input = rest;
        -1_i32
    } else if let Some(rest) = input.strip_prefix('+') {
        input = rest;
        1_i32
    } else {
        1_i32
    };
    input = input.strip_prefix('P').ok_or(4)?;
    if input.is_empty() {
        return Err(4);
    }
    let mut years = 0_i32;
    let mut months = 0_i32;
    let mut days = 0_i32;
    let mut had_part = false;
    while !input.is_empty() {
        let end = input.find(|ch: char| ch.is_ascii_alphabetic()).ok_or(4)?;
        let (number, suffix) = input.split_at(end);
        let (unit, remaining) = suffix.split_at(1);
        let value = number
            .parse::<i32>()
            .map_err(|_| 4)?
            .checked_mul(sign)
            .ok_or(4)?;
        match unit {
            "Y" => years = years.checked_add(value).ok_or(4)?,
            "M" => months = months.checked_add(value).ok_or(4)?,
            "W" => days = days.checked_add(value.checked_mul(7).ok_or(4)?).ok_or(4)?,
            "D" => days = days.checked_add(value).ok_or(4)?,
            _ => return Err(4),
        }
        had_part = true;
        input = remaining;
    }
    if !had_part {
        return Err(4);
    }
    Ok(Some(Period {
        years,
        months,
        days,
    }))
}

#[derive(Debug, Eq, PartialEq)]
pub enum RuleError {
    DateTime,
    ZoneIdUnpaired,
    Period,
}

#[derive(Debug, Eq, PartialEq)]
pub enum CycleError {
    /// A real policy uses a zone or period outside the currently paired owner calendar path.
    CalendarUnpaired,
    /// Epoch or calendar arithmetic exceeded the original value range.
    Overflow,
}
impl std::fmt::Display for CycleError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "RecurrenceRule cycle failed: {self:?}")
    }
}
impl std::error::Error for CycleError {}
impl std::fmt::Display for RuleError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "RecurrenceRule restore failed: {self:?}")
    }
}
impl std::error::Error for RuleError {}

/// Original immutable recurrence calendar fields.
#[derive(Clone, Eq, PartialEq)]
pub struct RecurrenceRule(Arc<Rule>);

/// The original nullable writePolicyAL values, formatted from the retained rule.
pub struct PolicyCycleFields {
    pub start: Option<String>,
    pub end: Option<String>,
    pub period: Option<String>,
}

impl RecurrenceRule {
    pub fn from_restore(start: Option<&str>, end: Option<&str>, period_text: Option<&str>)
        -> Result<Self, RuleError> {
        let result = (|| {
            let start = zoned(start.map(str::to_owned))?;
            let end = zoned(end.map(str::to_owned))?;
            let period = period(period_text.map(str::to_owned))?;
            Ok::<_, i32>(Rule { start, end, period })
        })();
        result.map(|rule| Self(Arc::new(rule))).map_err(|code| match code {
            2 => RuleError::DateTime,
            3 => RuleError::ZoneIdUnpaired,
            _ => RuleError::Period,
        })
    }

    pub(crate) fn persistence_fields(&self) -> PolicyCycleFields {
        PolicyCycleFields {
            start: self.0.start.as_ref().map(format_zoned),
            end: self.0.end.as_ref().map(format_zoned),
            period: self.0.period.as_ref().map(format_period),
        }
    }

    pub fn first_cycle_at(&self, now_millis: i64) -> Result<Option<(i64, i64)>, CycleError> {
        let rule = &self.0;
        if rule.period.is_none() {
            let millis = |value: &Zoned| value.instant_seconds.checked_mul(1_000)
                .and_then(|seconds| seconds.checked_add(i64::from(value.nanos / 1_000_000)))
                .ok_or(CycleError::Overflow);
            return match (&rule.start, &rule.end) {
                (Some(start), Some(end)) => Ok(Some((millis(start)?, millis(end)?))),
                _ => Ok(None),
            };
        }
        first_monthly_cycle(rule, now_millis).map_err(|code| match code {
            6 => CycleError::Overflow,
            _ => CycleError::CalendarUnpaired,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::RecurrenceRule;
    use chrono::DateTime;

    fn millis(value: &str) -> i64 {
        DateTime::parse_from_rfc3339(value).unwrap().timestamp() * 1_000
    }

    #[test]
    fn current_policy_month_and_exact_boundary() {
        let rule = RecurrenceRule::from_restore(Some("2025-01-26T00:00Z[Etc/UTC]"), None, Some("P1M")).unwrap();
        let fields = rule.persistence_fields();
        assert_eq!(fields.start.as_deref(), Some("2025-01-26T00:00Z[Etc/UTC]"));
        assert!(fields.end.is_none());
        assert_eq!(fields.period.as_deref(), Some("P1M"));
        assert_eq!(
            rule.first_cycle_at(millis("2026-09-27T00:00:00Z")),
            Ok(Some((
                millis("2026-09-26T00:00:00Z"),
                millis("2026-10-26T00:00:00Z"),
            )))
        );
        // Java's second-resolution comparison keeps an exact end instant in the prior cycle.
        assert_eq!(
            rule.first_cycle_at(millis("2025-02-26T00:00:00Z")),
            Ok(Some((
                millis("2025-01-26T00:00:00Z"),
                millis("2025-02-26T00:00:00Z"),
            )))
        );
    }

    #[test]
    fn clipped_month_uses_last_instant_of_last_day() {
        let rule = RecurrenceRule::from_restore(Some("2025-01-31T00:00Z[Etc/UTC]"), None, Some("P1M")).unwrap();
        assert_eq!(
            rule.first_cycle_at(millis("2025-03-01T00:00:00Z")),
            Ok(Some((
                millis("2025-02-28T23:59:59Z") + 999,
                millis("2025-03-31T00:00:00Z"),
            )))
        );
    }
}
