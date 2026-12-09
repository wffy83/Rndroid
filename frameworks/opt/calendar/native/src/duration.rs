// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calendar-common Duration's original loose RFC2445 parser and integer-width arithmetic.
use crate::error::{Error, Result};

/// The original six mutable fields; failed parsing leaves the already assigned prefix intact.
#[derive(Clone, Debug)]
pub struct Duration {
    /// Original sign, initialized to one before each parse.
    pub sign: i32,
    /// Parsed weeks.
    pub weeks: i32,
    /// Parsed days.
    pub days: i32,
    /// Parsed hours.
    pub hours: i32,
    /// Parsed minutes.
    pub minutes: i32,
    /// Parsed seconds.
    pub seconds: i32,
}

impl Default for Duration {
    fn default() -> Self {
        Self { sign: 1, weeks: 0, days: 0, hours: 0, minutes: 0, seconds: 0 }
    }
}

impl Duration {
    /// Parses the same UTF-16 input without imposing additional RFC validation.
    pub fn parse(&mut self, text: &[u16]) -> Result<()> {
        *self = Self::default();
        if text.is_empty() { return Ok(()); }
        let mut index = 0;
        match text[0] {
            45 => { self.sign = -1; index += 1; }
            43 => index += 1,
            _ => {}
        }
        if index == text.len() { return Ok(()); }
        if text[index] != 80 {
            let mut message = "Duration.parse(str='".encode_utf16().collect::<Vec<_>>();
            message.extend_from_slice(text);
            message.extend(format!("') expected 'P' at index={index}").encode_utf16());
            return Err(Error::date(message));
        }
        index += 1;
        if index == text.len() { return Ok(()); }
        if text[index] == 84 { index += 1; }
        let mut value = 0i32;
        while index < text.len() {
            match text[index] {
                digit @ 48..=57 => value = value.wrapping_mul(10)
                    .wrapping_add(i32::from(digit - 48)),
                87 => { self.weeks = value; value = 0; }
                72 => { self.hours = value; value = 0; }
                77 => { self.minutes = value; value = 0; }
                83 => { self.seconds = value; value = 0; }
                68 => { self.days = value; value = 0; }
                84 => {}
                other => {
                    let mut message = "Duration.parse(str='".encode_utf16().collect::<Vec<_>>();
                    message.extend_from_slice(text);
                    message.extend("') unexpected char '".encode_utf16());
                    message.push(other);
                    message.extend(format!("' at index={index}").encode_utf16());
                    return Err(Error::date(message));
                }
            }
            index += 1;
        }
        Ok(())
    }

    /// Original long factor times an int expression; large int components wrap before widening.
    pub fn millis(&self) -> i64 {
        let seconds = 604_800i32.wrapping_mul(self.weeks)
            .wrapping_add(86_400i32.wrapping_mul(self.days))
            .wrapping_add(3_600i32.wrapping_mul(self.hours))
            .wrapping_add(60i32.wrapping_mul(self.minutes))
            .wrapping_add(self.seconds);
        i64::from(1_000i32.wrapping_mul(self.sign)).wrapping_mul(i64::from(seconds))
    }

    /// The original addTo(long) does not perform calendar/DST arithmetic.
    pub fn add_to(&self, millis: i64) -> i64 { millis.wrapping_add(self.millis()) }
}
