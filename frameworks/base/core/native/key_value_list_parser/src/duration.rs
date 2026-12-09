// SPDX-License-Identifier: Apache-2.0
//! Non-escaping Duration.parse value operation needed by getDurationMillis.
//! Rust parses the original fixed grammar; no Matcher, Duration, cached Java
//! Pattern or caught parse-exception object escapes this value-only operation.
//! Full grammar matching precedes all number conversion, as in Duration.java.
use std::ops::Range;
fn same(unit: u16, ascii: u8) -> bool {
    unit == u16::from(ascii) || unit == u16::from(ascii.to_ascii_lowercase())
}
fn number(text: &[u16], position: &mut usize) -> Option<Range<usize>> {
    let start = *position;
    if matches!(text.get(*position), Some(43 | 45)) {
        *position += 1;
    }
    let first = *position;
    while text.get(*position).is_some_and(|c| (48..=57).contains(c)) {
        *position += 1;
    }
    (*position > first).then_some(start..*position)
}
fn part(text: &[u16], position: &mut usize, unit: u8) -> Option<Range<usize>> {
    let before = *position;
    let result = number(text, position);
    if result.is_some() && text.get(*position).is_some_and(|c| same(*c, unit)) {
        *position += 1;
        result
    } else {
        *position = before;
        None
    }
}
fn value(text: &[u16], range: Option<Range<usize>>, multiplier: i64) -> Option<i64> {
    let Some(range) = range else {
        return Some(0);
    };
    let units = &text[range];
    let negative = units[0] == 45;
    let mut position = usize::from(matches!(units[0], 43 | 45));
    let mut result = 0i64;
    // Negative accumulation also admits Long.MIN_VALUE, like the original parser.
    while position < units.len() {
        result = result
            .checked_mul(10)?
            .checked_sub(i64::from(units[position] - 48))?;
        position += 1;
    }
    if !negative {
        result = result.checked_neg()?;
    }
    result.checked_mul(multiplier)
}
pub(super) fn parse(text: &[u16]) -> Option<(i64, i32)> {
    if !text.first().is_some_and(|c| same(*c, b'P')) {
        return None;
    }
    let mut position = 1;
    let days = part(text, &mut position, b'D');
    let mut hours = None;
    let mut minutes = None;
    let mut seconds = None;
    let mut fraction = None;
    if text.get(position).is_some_and(|c| same(*c, b'T')) {
        let t = position;
        position += 1;
        hours = part(text, &mut position, b'H');
        minutes = part(text, &mut position, b'M');
        let before = position;
        if let Some(value) = number(text, &mut position) {
            if matches!(text.get(position), Some(44 | 46)) {
                position += 1;
                let start = position;
                while text.get(position).is_some_and(|c| (48..=57).contains(c)) {
                    position += 1;
                }
                if position - start > 9 {
                    return None;
                }
                fraction = Some(start..position);
            }
            if text.get(position).is_some_and(|c| same(*c, b'S')) {
                position += 1;
                seconds = Some(value);
            } else {
                return None;
            }
        } else {
            position = before;
        }
        // Original matcher.group(3) is tested with case-sensitive "T".equals.
        if position == t + 1 && text[t] == 84 {
            return None;
        }
    }
    if position != text.len()
        || (days.is_none() && hours.is_none() && minutes.is_none() && seconds.is_none())
    {
        return None;
    }
    let days = value(text, days, 86_400)?;
    let hours = value(text, hours, 3600)?;
    let minutes = value(text, minutes, 60)?;
    let seconds = value(text, seconds, 1)?;
    let mut nanos = 0i32;
    if let Some(range) = fraction {
        let length = range.len();
        for c in &text[range] {
            nanos = nanos * 10 + i32::from(*c - 48);
        }
        for _ in length..9 {
            nanos *= 10;
        }
        if seconds < 0 {
            nanos = -nanos;
        }
    }
    let seconds = days.checked_add(hours.checked_add(minutes.checked_add(seconds)?)?)?;
    let seconds = seconds.checked_add(i64::from(nanos.div_euclid(1_000_000_000)))?;
    Some((seconds, nanos.rem_euclid(1_000_000_000)))
}
