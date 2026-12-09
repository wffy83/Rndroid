// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/KeyValueListParser.java
// Copyright (C) 2015 The Android Open Source Project

//! Android `android.util.KeyValueListParser` state shared by framework consumers.
//!
//! The owner stores one ArrayMap-like hash-ordered mapping. `setString` clears it before
//! parsing, duplicate keys replace their value without moving the key, and a malformed pair
//! clears the entire mapping before reporting the original IllegalArgumentException boundary.#[allow(unused_imports)] // Some consumers are feature/test gated.

use native_utf16::EncodeUtf16 as _;


/// One malformed `key=value` element from `setString`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidPair {
    /// The element lacking `=`.
    pub pair: String,
    /// The complete value originally passed to `setString`.
    pub setting: String,
}

impl std::fmt::Display for InvalidPair {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "'{}' in '{}' is not a valid key-value pair",
            self.pair, self.setting)
    }
}
impl std::error::Error for InvalidPair {}

/// Original Duration.toMillis arithmetic overflow, not its caught parse failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DurationMillisOverflow;
impl std::fmt::Display for DurationMillisOverflow {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("long overflow")
    }
}
impl std::error::Error for DurationMillisOverflow {}

/// Original mutable parser object; callers retain this one instance across Settings changes.
pub struct KeyValueListParser {
    delimiter: char,
    values: Vec<(String, String)>,
}

impl KeyValueListParser {
    /// Constructs the parser without parsing a Settings value.
    pub fn new(delimiter: char) -> Self {
        Self { delimiter, values: Vec::new() }
    }

    /// `setString`: clear first, preserve ArrayMap hash/keyAt order, clear again on a bad pair.
    pub fn set_string(&mut self, setting: Option<&str>) -> Result<(), InvalidPair> {
        self.values.clear();
        let Some(setting) = setting else { return Ok(()); };
        // TextUtils.SimpleStringSplitter has no final empty token, but an empty token between
        // adjacent delimiters is visited and fails the same missing-'=' check.
        for pair in setting.split_terminator(self.delimiter) {
            let Some(separator) = pair.find('=') else {
                self.values.clear();
                return Err(InvalidPair { pair: pair.to_owned(), setting: setting.to_owned() });
            };
            let key = pair[..separator].trim_matches(|ch: char| ch <= '\u{20}');
            let value = pair[separator + 1..].trim_matches(|ch: char| ch <= '\u{20}');
            if let Some((_, previous)) = self.values.iter_mut()
                .find(|(previous, _)| previous.as_str() == key) {
                *previous = value.to_owned();
            } else {
                let hash = java_string_hash(key);
                // ArrayMap's mHashes is signed-sorted. New hash collisions are inserted after
                // the existing collision run, whereas a duplicate key keeps its old slot.
                let index = self.values.iter().position(|(stored, _)|
                    java_string_hash(stored) > hash).unwrap_or(self.values.len());
                self.values.insert(index, (key.to_owned(), value.to_owned()));
            }
        }
        Ok(())
    }

    /// `ArrayMap.size` after the latest `setString`, including malformed-input clearing.
    pub fn size(&self) -> usize { self.values.len() }

    /// `ArrayMap.keyAt` hash/collision order; returns None for an invalid native index.
    pub fn key_at(&self, index: usize) -> Option<&str> {
        self.values.get(index).map(|(key, _)| key.as_str())
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.iter().find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value.as_str())
    }

    /// Original `getString` default behavior.
    pub fn get_string<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.value(key).unwrap_or(default)
    }

    /// `Integer.parseInt` via the already-shared Java decimal parser.
    pub fn get_int(&self, key: &str, default: i32) -> i32 {
        self.value(key).and_then(|value| native_decimal_parse::i32_from_utf16(
            &value.to_utf16_vec())).unwrap_or(default)
    }

    /// `Long.parseLong` via the already-shared Java decimal parser.
    pub fn get_long(&self, key: &str, default: i64) -> i64 {
        self.value(key).and_then(|value| native_decimal_parse::i64_from_utf16(
            &value.to_utf16_vec())).unwrap_or(default)
    }

    /// Original getDurationMillis: catch decimal/Duration parse errors, but propagate
    /// Duration.toMillis's ArithmeticException. Duration internals are projected only
    /// for this real Settings consumer; there is no new date/time authority or cache.
    pub fn get_duration_millis(&self, key: &str, default: i64)
        -> Result<i64, DurationMillisOverflow> {
        let Some(value) = self.value(key) else { return Ok(default); };
        if !value.starts_with('P') && !value.starts_with('p') { return Ok(self.get_long(key, default)); }
        let Some((seconds, nanos)) = parse_duration_setting(value) else { return Ok(default); };
        seconds.checked_mul(1_000).and_then(|millis|
            millis.checked_add(i64::from(nanos / 1_000_000)))
            .ok_or(DurationMillisOverflow)
    }

    /// Java `Boolean.parseBoolean`: any present non-"true" value is false.
    pub fn get_boolean(&self, key: &str, default: bool) -> bool {
        self.value(key).map(|value| value.eq_ignore_ascii_case("true"))
            .unwrap_or(default)
    }

    /// Original Float.parseFloat with only NumberFormatException replaced by the fallback.
    /// Float parsing remains in the shared libcore owner, including Java whitespace/NaN/hex.
    pub fn get_float(&self, key: &str, default: f32) -> f32 {
        self.value(key).and_then(|value| native_float_client::parse(value).ok())
            .unwrap_or(default)
    }
}

// java.time.Duration.PATTERN and parseNumber/create/ofSeconds from this tree.
// getDurationMillis routes only leading P/p here, so its outer sign is absent.
fn parse_duration_setting(value: &str) -> Option<(i64, i32)> {
    let units = value.as_bytes();
    let mut position = 1;
    let mut days = 0i64;
    let mut hours = 0i64;
    let mut minutes = 0i64;
    let mut seconds = 0i64;
    let mut nanos = 0i32;
    let mut any = false;
    let number = |position: &mut usize| -> Option<i64> {
        let start = *position;
        if matches!(units.get(*position), Some(b'-' | b'+')) { *position += 1; }
        let first_digit = *position;
        while units.get(*position).map_or(false, u8::is_ascii_digit) { *position += 1; }
        if *position == first_digit { return None; }
        value[start..*position].parse().ok()
    };
    if !matches!(units.get(position), None | Some(b'T' | b't')) {
        days = number(&mut position)?;
        if !matches!(units.get(position), Some(b'D' | b'd')) { return None; }
        position += 1;
        days = days.checked_mul(86_400)?;
        any = true;
    }
    if position < units.len() {
        let time_start = position;
        if !matches!(units.get(position), Some(b'T' | b't')) { return None; }
        position += 1;
        let mut last_part = 0;
        while position < units.len() {
            let part = number(&mut position)?;
            match units.get(position) {
                Some(b'H' | b'h') if last_part < 1 => {
                    hours = part.checked_mul(3_600)?; last_part = 1;
                }
                Some(b'M' | b'm') if last_part < 2 => {
                    minutes = part.checked_mul(60)?; last_part = 2;
                }
                Some(b'S' | b's' | b'.' | b',') if last_part < 3 => {
                    seconds = part; last_part = 3;
                    if matches!(units.get(position), Some(b'.' | b',')) {
                        position += 1;
                        let start = position;
                        while units.get(position).map_or(false, u8::is_ascii_digit) {
                            if position - start == 9 { return None; }
                            nanos = nanos * 10 + i32::from(units[position] - b'0');
                            position += 1;
                        }
                        for _ in position - start..9 { nanos *= 10; }
                        if seconds < 0 { nanos = -nanos; }
                    }
                    if !matches!(units.get(position), Some(b'S' | b's')) { return None; }
                }
                _ => return None,
            }
            any = true;
            position += 1;
        }
        // Preserve the baseline's case-sensitive "T".equals(group(3)) test.
        if &value[time_start..] == "T" { return None; }
    }
    if !any { return None; }
    let seconds = days.checked_add(hours.checked_add(minutes.checked_add(seconds)?)?)?;
    let seconds = seconds.checked_add(i64::from(nanos.div_euclid(1_000_000_000)))?;
    Some((seconds, nanos.rem_euclid(1_000_000_000)))
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
