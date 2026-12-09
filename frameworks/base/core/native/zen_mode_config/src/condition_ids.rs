// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Built-in provider condition ID parsing from ZenModeConfig. No calendar, alarm or subscription
//! authority lives in these values; consumers keep those states in their original providers.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

use crate::native_notification_condition::Condition;
use crate::native_uri::StringUri;
use native_decimal_parse::{i32_from_utf16, i64_from_utf16};

fn matches_text(units: &[u16], text: &str) -> bool { units.iter().copied().eq(text.encode_utf16()) }
fn system_id(id: Option<&StringUri>) -> Result<bool, String> {
    Condition::is_valid_id(id, &[0x61, 0x6e, 0x64, 0x72, 0x6f, 0x69, 0x64])
}
fn boolean(value: Option<&[u16]>) -> bool {
    value.and_then(|v| String::from_utf16(v).ok()).map_or(false, |v| v.eq_ignore_ascii_case("true"))
}

/// Returns zero for a non-countdown or an invalid long; negative nonzero times remain valid IDs.
pub fn countdown_time(id: Option<&StringUri>) -> Result<i64, String> {
    if !system_id(id)? { return Ok(0); }
    let id = id.expect("validated non-null condition");
    let segments = id.path_segments()?;
    if segments.len() < 2 || !matches_text(&segments[0], "countdown") { return Ok(0); }
    if let Some(time) = i64_from_utf16(&segments[1]) { return Ok(time); }
    crate::native_log_output::warning(crate::native_log_output::SYSTEM, "ZenModeConfig",
        &format!("Error parsing countdown condition: {}", String::from_utf16_lossy(id.as_utf16())));
    Ok(0)
}

/// The alarm flag requires a valid nonzero countdown and the original third "alarm" segment.
pub fn countdown_is_alarm(id: Option<&StringUri>) -> Result<bool, String> {
    if countdown_time(id)? == 0 { return Ok(false); }
    let segments = id.expect("validated countdown").path_segments()?;
    Ok(segments.len() >= 4 && matches_text(&segments[2], "alarm") && boolean(Some(&segments[3])))
}

/// ScheduleInfo parsed fields. nextAlarm is runtime state and starts at zero, not from the URI.
#[derive(Clone, Debug)]
pub struct ScheduleInfo {
    /// Original day integers, including duplicates/out-of-range values; no new validation.
    pub days: Option<Vec<i32>>,
    /// Start hour, 0 through 23.
    pub start_hour: i32,
    /// Start minute, 0 through 59.
    pub start_minute: i32,
    /// End hour, 0 through 23.
    pub end_hour: i32,
    /// End minute, 0 through 59.
    pub end_minute: i32,
    /// Boolean.parseBoolean query value, false for missing/unrecognized strings.
    pub exit_at_alarm: bool,
    /// Subsequent alarm state owned by the schedule consumer.
    pub next_alarm: i64,
}

fn hour_minute(value: Option<&[u16]>) -> Option<(i32, i32)> {
    let value = value?;
    let dot = value.iter().position(|u| *u == 0x2e)?;
    if dot == 0 || dot + 1 >= value.len() { return None; }
    let hour = i32_from_utf16(&value[..dot])?;
    let minute = i32_from_utf16(&value[dot + 1..])?;
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour, minute))
}
fn days(value: Option<&[u16]>) -> Option<Vec<i32>> {
    let mut tokens: Vec<_> = value?.split(|u| *u == 0x2e).collect();
    // String.split(regex) drops trailing empties; its empty-input singleton still fails parse.
    while tokens.last().map_or(false, |s| s.is_empty()) { tokens.pop(); }
    if tokens.is_empty() { return None; }
    tokens.into_iter().map(|token| i32_from_utf16(token).filter(|day| *day != -1)).collect()
}
fn has_path(id: Option<&StringUri>, path: &str) -> Result<bool, String> {
    if !system_id(id)? { return Ok(false); }
    let parts = id.expect("validated non-null condition").path_segments()?;
    Ok(parts.len() == 1 && matches_text(&parts[0], path))
}

/// tryParseScheduleConditionId permits missing days; the validity getter applies allowNever.
pub fn schedule(id: Option<&StringUri>) -> Result<Option<ScheduleInfo>, String> {
    if !has_path(id, "schedule")? { return Ok(None); }
    let id = id.expect("validated schedule");
    let start = hour_minute(id.query_parameter("start")?.as_deref());
    let end = hour_minute(id.query_parameter("end")?.as_deref());
    let (Some((start_hour, start_minute)), Some((end_hour, end_minute))) = (start, end)
        else { return Ok(None); };
    Ok(Some(ScheduleInfo { days: days(id.query_parameter("days")?.as_deref()),
        start_hour, start_minute, end_hour, end_minute,
        exit_at_alarm: boolean(id.query_parameter("exitAtAlarm")?.as_deref()), next_alarm: 0 }))
}

/// Original isValidScheduleConditionId overloads, without sanitizing day ranges or duplicates.
pub fn valid_schedule(id: Option<&StringUri>, allow_never: bool) -> Result<bool, String> {
    Ok(schedule(id)?.map_or(false, |s| allow_never || s.days.map_or(false, |d| !d.is_empty())))
}

/// Original EventInfo value and defaults; reply/user/calendar IDs are not range-validated.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventInfo {
    /// USER_NULL when absent or malformed, for later resolution by the provider.
    pub user_id: i32,
    /// Null for absent/empty calendar names, otherwise original decoded UTF-16.
    pub calendar_name: Option<Vec<u16>>,
    /// Optional signed calendar identifier.
    pub calendar_id: Option<i64>,
    /// Reply selection, zero when absent or malformed.
    pub reply: i32,
}

/// tryParseEventConditionId; one exact event path is sufficient even without query parameters.
pub fn event(id: Option<&StringUri>) -> Result<Option<EventInfo>, String> {
    if !has_path(id, "event")? { return Ok(None); }
    let id = id.expect("validated event");
    Ok(Some(EventInfo {
        user_id: id.query_parameter("userId")?.as_deref().and_then(i32_from_utf16).unwrap_or(-10000),
        calendar_name: id.query_parameter("calendar")?.filter(|name| !name.is_empty()),
        calendar_id: id.query_parameter("calendarId")?.as_deref().and_then(i64_from_utf16),
        reply: id.query_parameter("reply")?.as_deref().and_then(i32_from_utf16).unwrap_or(0),
    }))
}
