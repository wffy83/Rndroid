// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original recurrence-set initialization used by Instances, not an alternate recurrence engine.
use crate::{error::{Error, Result}, event_recurrence::{self, EventRecurrence}, time::{Time, TIMEZONE_UTC}};

/// The four original nullable recurrence arrays. Empty is not substituted for null.
#[derive(Default)]
pub struct RecurrenceSet {
    /// Original RRULE array.
    pub rules: Option<Vec<EventRecurrence>>,
    /// Original UTC millisecond RDATE array.
    pub dates: Option<Vec<i64>>,
    /// Original EXRULE array.
    pub exclusions: Option<Vec<EventRecurrence>>,
    /// Original UTC millisecond EXDATE array.
    pub excluded_dates: Option<Vec<i64>>,
}
fn nonempty(value: Option<&[u16]>) -> Option<&[u16]> { value.filter(|value| !value.is_empty()) }
fn rules(value: Option<&[u16]>) -> Result<Option<Vec<EventRecurrence>>> {
    let Some(value) = nonempty(value) else { return Ok(None); };
    let mut rules = Vec::new();
    for line in event_recurrence::split(value, 10) {
        let mut rule = EventRecurrence::default();
        rule.parse(line)?;
        rules.push(rule);
    }
    Ok(Some(rules))
}
fn dates(value: Option<&[u16]>) -> Result<Option<Vec<i64>>> {
    let Some(value) = nonempty(value) else { return Ok(None); };
    let mut values = Vec::new();
    for line in event_recurrence::split(value, 10) {
        values.extend(RecurrenceSet::parse_dates(line)?);
    }
    Ok(Some(values))
}
impl RecurrenceSet {
    /// Original init order and guard: exclusion-only input is not parsed.
    pub fn new(rule: Option<&[u16]>, date: Option<&[u16]>, exclusion: Option<&[u16]>,
        excluded_date: Option<&[u16]>) -> Result<Self> {
        let mut set = Self::default();
        if nonempty(rule).is_some() || nonempty(date).is_some() {
            set.rules = rules(rule)?;
            set.dates = dates(date)?;
            set.exclusions = rules(exclusion)?;
            set.excluded_dates = dates(excluded_date)?;
        }
        Ok(set)
    }
    /// Original nullable-array test, including a present zero-length parsed array.
    pub fn has_recurrence(&self) -> bool { self.rules.is_some() || self.dates.is_some() }
    /// Original TZ prefix, comma split and repeated timezone reset. Only the actual
    /// IllegalArgumentException from Time.parse is converted to InvalidFormatException.
    pub fn parse_dates(input: &[u16]) -> Result<Vec<i64>> {
        let (zone, recurrence) = input.iter().position(|unit| *unit == 59)
            .map_or((TIMEZONE_UTC, input), |position| (&input[..position], &input[position + 1..]));
        let time = Time::new(Some(zone))?;
        let mut dates = Vec::new();
        for raw in event_recurrence::split(recurrence, 44) {
            match time.parse(Some(raw)) {
                Err(error) if native_throwable_sdk::has_catch_membership(error.original(),
                    native_throwable_sdk::CatchMembership::IllegalArgument) => {
                    let mut message: Vec<u16> =
                        "IllegalArgumentException thrown when parsing time ".encode_utf16().collect();
                    message.extend_from_slice(raw);
                    message.extend(" in recurrence ".encode_utf16());
                    message.extend_from_slice(recurrence);
                    return Err(Error::invalid_format(message));
                }
                result => result?,
            }
            dates.push(time.to_millis());
            time.set_timezone(Some(zone))?;
        }
        Ok(dates)
    }
}
