// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached EventRecurrence RRULE parser, preserving API-34's permissive rules and prefixes.
use crate::error::{Error, Result};

/// Original recurrence frequency values.
pub const SECONDLY: i32 = 1;
/// Original MINUTELY.
pub const MINUTELY: i32 = 2;
/// Original HOURLY.
pub const HOURLY: i32 = 3;
/// Original DAILY.
pub const DAILY: i32 = 4;
/// Original WEEKLY.
pub const WEEKLY: i32 = 5;
/// Original MONTHLY.
pub const MONTHLY: i32 = 6;
/// Original YEARLY.
pub const YEARLY: i32 = 7;
/// Original Sunday bit.
pub const SU: i32 = 0x10000;
/// Original Monday bit.
pub const MO: i32 = 0x20000;
/// Original Tuesday bit.
pub const TU: i32 = 0x40000;
/// Original Wednesday bit.
pub const WE: i32 = 0x80000;
/// Original Thursday bit.
pub const TH: i32 = 0x100000;
/// Original Friday bit.
pub const FR: i32 = 0x200000;
/// Original Saturday bit.
pub const SA: i32 = 0x400000;

/// Original array plus separate active count. resetFields does not clear old arrays.
#[derive(Default)]
pub struct RuleList {
    values: Vec<i32>,
    count: usize,
}
impl RuleList {
    /// Exactly the original active array prefix.
    pub fn active(&self) -> &[i32] { &self.values[..self.count] }
    fn replace(&mut self, values: Vec<i32>) { self.count = values.len(); self.values = values; }
}
/// Parsed fields consumed by the original RecurrenceProcessor.
#[derive(Default)]
pub struct EventRecurrence {
    /// Original frequency.
    pub freq: i32,
    /// UNTIL is not validated by API-34's VALIDATE_UNTIL=false parser.
    pub until: Option<Vec<u16>>,
    /// Original count; negative parsed values normalize only after Log.d returns.
    pub count: i32,
    /// Original interval.
    pub interval: i32,
    /// Original week start; parser default is Monday.
    pub wkst: i32,
    /// Original second list.
    pub by_second: RuleList,
    /// Original minute list.
    pub by_minute: RuleList,
    /// Original hour list.
    pub by_hour: RuleList,
    /// Original day bits.
    pub by_day: RuleList,
    /// Original parallel day ordinal list.
    pub by_day_num: RuleList,
    /// Original month-day list.
    pub by_month_day: RuleList,
    /// Original year-day list.
    pub by_year_day: RuleList,
    /// Original week-number list.
    pub by_week_no: RuleList,
    /// Original month list.
    pub by_month: RuleList,
    /// Original set-position list.
    pub by_set_pos: RuleList,
}
fn matches(value: &[u16], expected: &str) -> bool { value.iter().copied().eq(expected.encode_utf16()) }
fn invalid(prefix: &str, value: &[u16]) -> Error {
    let mut message: Vec<u16> = prefix.encode_utf16().collect();
    message.extend_from_slice(value); Error::invalid_format(message)
}
/// String.split(regex) for these literal separators: discard trailing empty strings;
/// an empty input with no separator still produces its one original empty element.
pub(crate) fn split(value: &[u16], separator: u16) -> Vec<&[u16]> {
    if !value.contains(&separator) { return vec![value]; }
    let mut result: Vec<_> = value.split(|unit| *unit == separator).collect();
    while result.last().map_or(false, |value| value.is_empty()) { result.pop(); }
    result
}
fn integer(mut value: &[u16], min: i32, max: i32, allow_zero: bool) -> Result<i32> {
    // charAt(0) is OUTSIDE the original catch(NumberFormatException).
    if value.is_empty() {
        return Err(Error::Original(native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&"length=0; index=0".encode_utf16().collect::<Vec<_>>()))));
    }
    if value[0] == 43 { value = &value[1..]; }
    let parsed = match native_integer_client::parse_int(Some(value)) {
        Ok(parsed) => parsed,
        Err(original) if native_throwable_sdk::has_catch_membership(&original,
            native_throwable_sdk::CatchMembership::NumberFormat) => {
                return Err(invalid("Invalid integer value: ", value));
            }
        Err(original) => return Err(Error::Original(original)),
    };
    if parsed < min || parsed > max || (parsed == 0 && !allow_zero) {
        return Err(invalid("Integer value out of range: ", value));
    }
    Ok(parsed)
}
fn number_list(value: &[u16], min: i32, max: i32, allow_zero: bool) -> Result<Vec<i32>> {
    split(value, 44).into_iter().map(|value| integer(value, min, max, allow_zero)).collect()
}
fn weekday(value: &[u16]) -> Option<i32> {
    for (name, number) in [("SU", SU), ("MO", MO), ("TU", TU), ("WE", WE),
        ("TH", TH), ("FR", FR), ("SA", SA)] {
        if matches(value, name) { return Some(number); }
    }
    None
}
/// Original day2TimeDay, including the actual RuntimeException on an invalid bit.
pub fn day_to_time(day: i32) -> Result<i32> {
    match day { SU => Ok(0), MO => Ok(1), TU => Ok(2), WE => Ok(3), TH => Ok(4),
        FR => Ok(5), SA => Ok(6), _ => Err(native_throwable_sdk::runtime_exception_message(
            Some(&format!("bad day of week: {day}").encode_utf16().collect::<Vec<_>>())).into()) }
}
fn day_string(day: i32) -> Result<&'static str> {
    match day { SU => Ok("SU"), MO => Ok("MO"), TU => Ok("TU"), WE => Ok("WE"),
        TH => Ok("TH"), FR => Ok("FR"), SA => Ok("SA"),
        _ => Err(native_throwable_sdk::illegal_argument_message(
            Some(&format!("bad day argument: {day}").encode_utf16().collect::<Vec<_>>())).into()) }
}
fn debug(prefix: &str, value: &[u16]) -> Result<()> {
    let mut message: Vec<u16> = prefix.encode_utf16().collect();
    message.extend_from_slice(value);
    native_log_output::debug_nullable(native_log_output::MAIN,
        Some(&"EventRecur".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
    Ok(())
}
impl EventRecurrence {
    /// Original toString spelling and order, including its BYHOUR/BYSECOND label bug.
    /// UNTIL remains the original UTF-16 String, without a lossy UTF-8 round trip.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>> {
        let mut out: Vec<u16> = "FREQ=".encode_utf16().collect();
        out.extend(match self.freq { SECONDLY => "SECONDLY", MINUTELY => "MINUTELY",
            HOURLY => "HOURLY", DAILY => "DAILY", WEEKLY => "WEEKLY", MONTHLY => "MONTHLY",
            YEARLY => "YEARLY", _ => "" }.encode_utf16());
        if let Some(until) = self.until.as_ref().filter(|value| !value.is_empty()) {
            out.extend(";UNTIL=".encode_utf16()); out.extend_from_slice(until);
        }
        for (label, value) in [(";COUNT=", self.count), (";INTERVAL=", self.interval)] {
            if value != 0 { out.extend(label.encode_utf16()); out.extend(value.to_string().encode_utf16()); }
        }
        if self.wkst != 0 { out.extend(";WKST=".encode_utf16()); out.extend(day_string(self.wkst)?.encode_utf16()); }
        fn numbers(out: &mut Vec<u16>, label: &str, values: &[i32]) {
            if values.is_empty() { return; }
            out.extend(label.encode_utf16());
            for (index, value) in values.iter().enumerate() {
                if index != 0 { out.push(44); }
                out.extend(value.to_string().encode_utf16());
            }
        }
        numbers(&mut out, ";BYSECOND=", self.by_second.active());
        numbers(&mut out, ";BYMINUTE=", self.by_minute.active());
        numbers(&mut out, ";BYSECOND=", self.by_hour.active());
        for (index, (day, number)) in self.by_day.active().iter().zip(self.by_day_num.active()).enumerate() {
            if index == 0 { out.extend(";BYDAY=".encode_utf16()); } else { out.push(44); }
            if *number != 0 { out.extend(number.to_string().encode_utf16()); }
            out.extend(day_string(*day)?.encode_utf16());
        }
        for (label, list) in [(";BYMONTHDAY=", &self.by_month_day), (";BYYEARDAY=", &self.by_year_day),
            (";BYWEEKNO=", &self.by_week_no), (";BYMONTH=", &self.by_month), (";BYSETPOS=", &self.by_set_pos)] {
            numbers(&mut out, label, list.active());
        }
        Ok(out)
    }
    fn reset_fields(&mut self) {
        self.until = None; self.freq = 0; self.count = 0; self.interval = 0;
        for list in [&mut self.by_second, &mut self.by_minute, &mut self.by_hour,
            &mut self.by_day, &mut self.by_day_num, &mut self.by_month_day,
            &mut self.by_year_day, &mut self.by_week_no, &mut self.by_month, &mut self.by_set_pos] {
            list.count = 0;
        }
        // Original resetFields deliberately leaves wkst and all allocated arrays alone.
    }
    /// Parses the actual UTF-16 RRULE using original String default-Locale casing.
    pub fn parse(&mut self, recurrence: &[u16]) -> Result<()> {
        self.reset_fields();
        let upper = native_string_case_client::uppercase_default(recurrence)?;
        let input = upper.as_deref().unwrap_or(recurrence);
        let mut flags = 0u32;
        for part in split(input, 59) {
            if part.is_empty() { continue; }
            let equal = part.iter().position(|unit| *unit == 61)
                .filter(|position| *position > 0).ok_or_else(|| invalid("Missing LHS in ", part))?;
            let lhs = &part[..equal]; let rhs = &part[equal + 1..];
            if rhs.is_empty() { return Err(invalid("Missing RHS in ", part)); }
            let flag = self.parse_part(lhs, rhs)?;
            if flags & flag != 0 {
                let mut message: Vec<u16> = "Part ".encode_utf16().collect();
                message.extend_from_slice(lhs); message.extend(" was specified twice".encode_utf16());
                return Err(Error::invalid_format(message));
            }
            flags |= flag;
        }
        if flags & (1 << 13) == 0 { self.wkst = MO; }
        if flags & 1 == 0 { return Err(invalid("Must specify a FREQ value", &[])); }
        if flags & 6 == 6 {
            let mut message: Vec<u16> = "Warning: rrule has both UNTIL and COUNT: ".encode_utf16().collect();
            message.extend_from_slice(recurrence);
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&"EventRecur".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
        }
        Ok(())
    }
    fn parse_part(&mut self, name: &[u16], value: &[u16]) -> Result<u32> {
        let names = ["FREQ", "UNTIL", "COUNT", "INTERVAL", "BYSECOND", "BYMINUTE",
            "BYHOUR", "BYDAY", "BYMONTHDAY", "BYYEARDAY", "BYWEEKNO", "BYMONTH", "BYSETPOS", "WKST"];
        let part = names.iter().position(|candidate| matches(name, candidate));
        let part = match part {
            Some(part) => part,
            None if name.starts_with(&[88, 45]) => return Ok(0),
            None => return Err(invalid("Couldn't find parser for ", name)),
        };
        match part {
            0 => self.freq = ["SECONDLY", "MINUTELY", "HOURLY", "DAILY", "WEEKLY", "MONTHLY", "YEARLY"]
                .iter().position(|candidate| matches(value, candidate)).map(|index| index as i32 + 1)
                .ok_or_else(|| invalid("Invalid FREQ value: ", value))?,
            1 => self.until = Some(value.to_vec()),
            2 => {
                self.count = integer(value, i32::MIN, i32::MAX, true)?;
                if self.count < 0 { debug("Invalid Count. Forcing COUNT to 1 from ", value)?; self.count = 1; }
            }
            3 => {
                self.interval = integer(value, i32::MIN, i32::MAX, true)?;
                if self.interval < 1 { debug("Invalid Interval. Forcing INTERVAL to 1 from ", value)?; self.interval = 1; }
            }
            4 => self.by_second.replace(number_list(value, 0, 59, true)?),
            5 => self.by_minute.replace(number_list(value, 0, 59, true)?),
            6 => self.by_hour.replace(number_list(value, 0, 23, true)?),
            7 => {
                let mut days = Vec::new(); let mut ordinals = Vec::new();
                for item in split(value, 44) {
                    let (ordinal, day) = if item.len() > 2 {
                        let start = item.len() - 2;
                        (integer(&item[..start], -53, 53, false)?, &item[start..])
                    } else { (0, item) };
                    let day = weekday(day).ok_or_else(|| invalid("Invalid BYDAY value: ", item))?;
                    days.push(day); ordinals.push(ordinal);
                }
                // The original publishes both arrays/count only after the full local parse.
                self.by_day.replace(days); self.by_day_num.replace(ordinals);
            }
            8 => self.by_month_day.replace(number_list(value, -31, 31, false)?),
            9 => self.by_year_day.replace(number_list(value, -366, 366, false)?),
            10 => self.by_week_no.replace(number_list(value, -53, 53, false)?),
            11 => self.by_month.replace(number_list(value, 1, 12, false)?),
            12 => self.by_set_pos.replace(number_list(value, i32::MIN, i32::MAX, true)?),
            13 => self.wkst = weekday(value).ok_or_else(|| invalid("Invalid WKST value: ", value))?,
            _ => unreachable!("original fixed part-parser table"),
        }
        Ok(1 << part)
    }
}
