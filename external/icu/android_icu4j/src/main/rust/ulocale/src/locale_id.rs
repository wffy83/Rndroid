// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! LocaleIDParser's base/field parsing used by ULocale and resource fallback.
//! This is not ULocale.getName's separate BCP47 conversion or keyword mapping.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::locale_ids::{LANGUAGES, REGIONS};
use std::collections::BTreeMap;

const DONE: u16 = 0xffff;
fn lower(c: u16) -> u16 {
    if (65..=90).contains(&c) {
        c + 32
    } else {
        c
    }
}
fn upper(c: u16) -> u16 {
    if (97..=122).contains(&c) {
        c - 32
    } else {
        c
    }
}
fn alpha(c: u16) -> bool {
    (65..=90).contains(&c) || (97..=122).contains(&c)
}
fn terminator(c: u16) -> bool {
    matches!(c, 64 | 46 | DONE)
}
fn separator_or_end(c: u16) -> bool {
    matches!(c, 95 | 45) || terminator(c)
}
fn mapped<'a>(input: &[u16], table: &'a [(&str, &str)]) -> Option<&'a str> {
    table
        .iter()
        .find(|(key, _)| input.iter().copied().eq(key.bytes().map(u16::from)))
        .map(|(_, value)| *value)
}

pub struct Parts {
    pub language: Vec<u16>,
    pub script: Vec<u16>,
    pub region: Vec<u16>,
    pub variant: Vec<u16>,
}

struct Parser<'a> {
    id: &'a [u16],
    index: usize,
    buffer: Vec<u16>,
    had_country: bool,
}
impl<'a> Parser<'a> {
    fn new(id: &'a [u16]) -> Self {
        Self {
            id,
            index: 0,
            buffer: Vec::new(),
            had_country: false,
        }
    }
    fn next(&mut self) -> u16 {
        let value = if self.index == self.id.len() {
            DONE
        } else {
            self.id[self.index]
        };
        self.index += 1;
        value
    }
    fn at_terminator(&self) -> bool {
        self.index >= self.id.len() || terminator(self.id[self.index])
    }
    fn skip_item(&mut self) {
        while !separator_or_end(self.next()) {}
        self.index -= 1;
    }
    fn experimental(&self) -> bool {
        self.id.len() > 2
            && matches!(self.id[0], 73 | 105 | 88 | 120)
            && matches!(self.id[1], 45 | 95)
    }
    fn skip_language(&mut self) {
        if self.experimental() {
            self.index = 2;
        }
        self.skip_item();
    }
    fn language(&mut self) -> usize {
        if self.experimental() {
            self.buffer.extend_from_slice(&[lower(self.id[0]), 45]);
            self.index = 2;
        }
        loop {
            let c = self.next();
            if separator_or_end(c) {
                break;
            }
            self.buffer.push(lower(c));
        }
        self.index -= 1;
        if self.buffer.len() == 3 {
            if let Some(value) = mapped(&self.buffer, LANGUAGES) {
                self.buffer = value.to_utf16_vec();
            }
        }
        0
    }
    fn skip_script(&mut self) {
        if self.at_terminator() {
            return;
        }
        let old_index = self.index;
        self.index += 1;
        loop {
            let c = self.next();
            if separator_or_end(c) || !alpha(c) {
                break;
            }
        }
        self.index -= 1;
        if self.index - old_index != 5 {
            self.index = old_index;
        }
    }
    fn script(&mut self) -> usize {
        if self.at_terminator() {
            return self.buffer.len();
        }
        let old_index = self.index;
        self.index += 1;
        let mut start = self.buffer.len();
        let mut first = true;
        loop {
            let c = self.next();
            if separator_or_end(c) || !alpha(c) {
                break;
            }
            if first {
                self.buffer.extend_from_slice(&[95, upper(c)]);
                first = false;
            } else {
                self.buffer.push(lower(c));
            }
        }
        self.index -= 1;
        // Preserve the original index-count test, including where a non-letter
        // stops scanning; do not replace it with a general BCP47 validator.
        if self.index - old_index != 5 {
            self.index = old_index;
            self.buffer.truncate(start);
        } else {
            start += 1;
        }
        start
    }
    fn skip_country(&mut self) {
        if self.at_terminator() {
            return;
        }
        if matches!(self.id[self.index], 95 | 45) {
            self.index += 1;
        }
        let old_index = self.index;
        self.skip_item();
        if !(2..=3).contains(&(self.index - old_index)) {
            self.index = old_index;
        }
    }
    fn country(&mut self) -> usize {
        if self.at_terminator() {
            return self.buffer.len();
        }
        let old_index = self.index;
        self.index += 1;
        let mut start = self.buffer.len();
        let mut first = true;
        loop {
            let c = self.next();
            if separator_or_end(c) {
                break;
            }
            if first {
                self.had_country = true;
                self.buffer.push(95);
                start += 1;
                first = false;
            }
            self.buffer.push(upper(c));
        }
        self.index -= 1;
        let length = self.buffer.len() - start;
        if length != 0 && !(2..=3).contains(&length) {
            self.index = old_index;
            start -= 1;
            self.buffer.truncate(start);
            self.had_country = false;
        } else if length == 3 {
            if let Some(value) = mapped(&self.buffer[start..], REGIONS) {
                self.buffer.truncate(start);
                self.buffer.extend(value.encode_utf16());
            }
        }
        start
    }
    fn variant(&mut self) -> usize {
        let mut output_start = self.buffer.len();
        let (mut start, mut need_separator, mut skipping, mut first) = (true, true, false, true);
        loop {
            let mut c = self.next();
            if c == DONE {
                break;
            }
            if c == 46 {
                start = false;
                skipping = true;
            } else if c == 64 {
                if self.id[self.index..].contains(&61) {
                    break;
                }
                skipping = false;
                start = false;
                need_separator = true;
            } else if start {
                start = false;
                if !matches!(c, 95 | 45) {
                    self.index -= 1;
                }
            } else if !skipping {
                if need_separator {
                    need_separator = false;
                    if first && !self.had_country {
                        self.buffer.push(95);
                        output_start += 1;
                    }
                    self.buffer.push(95);
                    if first {
                        output_start += 1;
                        first = false;
                    }
                }
                c = upper(c);
                if matches!(c, 45 | 44) {
                    c = 95;
                }
                self.buffer.push(c);
            }
        }
        self.index -= 1;
        output_start
    }

    fn base(&mut self) {
        self.language();
        self.script();
        self.country();
        self.variant();
        if self.buffer.last() == Some(&95) {
            self.buffer.pop();
        }
    }

    // LocaleIDParser's non-canonicalizing keyword path, called after base parsing.
    // In particular, do not split on ';' before finding '=': the original key
    // scanner stops only at '=' or DONE. Values retain their case and extra '='.
    fn keywords(&mut self) {
        fn trim(mut value: &[u16]) -> &[u16] {
            while value.first().map_or(false, |c| *c <= 32) {
                value = &value[1..];
            }
            while value.last().map_or(false, |c| *c <= 32) {
                value = &value[..value.len() - 1];
            }
            value
        }
        let Some(at) = self.id[self.index..].iter().position(|c| *c == 64) else {
            return;
        };
        self.index += at + 1;
        if self.index == self.id.len() {
            return;
        }
        let mut keywords = BTreeMap::new();
        loop {
            let start = self.index;
            while !matches!(self.next(), 61 | DONE) {}
            self.index -= 1;
            let key: Vec<u16> = trim(&self.id[start..self.index])
                .iter()
                .copied()
                .map(lower)
                .collect();
            if key.is_empty() || self.next() == DONE {
                break;
            }
            let start = self.index;
            while !matches!(self.next(), 59 | DONE) {}
            self.index -= 1;
            let value = trim(&self.id[start..self.index]);
            if !value.is_empty() {
                // The first nonempty value wins, not the last assignment.
                keywords.entry(key).or_insert_with(|| value.to_vec());
            }
            if self.next() != 59 {
                break;
            }
        }
        let mut first = true;
        for (key, value) in keywords {
            self.buffer.push(if first { 64 } else { 59 });
            first = false;
            self.buffer.extend(key);
            self.buffer.push(61);
            self.buffer.extend(value);
        }
    }
}

/// LocaleIDParser.getLanguageScriptCountryVariant, with no ULocale constructor normalization.
pub fn parts(input: &[u16]) -> Parts {
    let mut parser = Parser::new(input);
    let start = parser.language();
    let language = parser.buffer[start..].to_vec();
    let start = parser.script();
    let script = parser.buffer[start..].to_vec();
    let start = parser.country();
    let region = parser.buffer[start..].to_vec();
    let start = parser.variant();
    let variant = parser.buffer[start..].to_vec();
    Parts {
        language,
        script,
        region,
        variant,
    }
}

/// Static ULocale.getScript uses the raw LocaleIDParser, not ULocale.getName.
pub fn script(input: &[u16]) -> Vec<u16> {
    let mut parser = Parser::new(input);
    parser.skip_language();
    let start = parser.script();
    parser.buffer[start..].to_vec()
}

/// Static ULocale.getVariant, including the original skipCountry cursor behavior.
pub fn variant(input: &[u16]) -> Vec<u16> {
    let mut parser = Parser::new(input);
    parser.skip_language();
    parser.skip_script();
    parser.skip_country();
    let start = parser.variant();
    parser.buffer[start..].to_vec()
}

/// LocaleIDParser.getBaseName normalizes fields, drops the codepage/keywords,
/// and removes exactly one unwanted trailing underscore.
pub fn normalized_base(input: &[u16]) -> Vec<u16> {
    let mut parser = Parser::new(input);
    parser.base();
    parser.buffer
}

/// LocaleIDParser.getName, including sorted keywords, first duplicate wins,
/// Java String.trim (not Unicode whitespace) and case-preserving values.
/// ULocale's BCP47/root/und preprocessing belongs to its caller.
pub fn normalized_name(input: &[u16]) -> Vec<u16> {
    let mut parser = Parser::new(input);
    parser.base();
    parser.keywords();
    parser.buffer
}

/// Original LocaleIDParser keyword rules; use the same first-value/sorted parser
/// as getName, without applying ULocale constructor or BCP47 conversion.
pub fn keyword_value(input: &[u16], mut keyword: &[u16]) -> Option<Vec<u16>> {
    let mut parser = Parser::new(input);
    parser.keywords();
    if parser.buffer.is_empty() {
        return None;
    }
    while keyword.first().map_or(false, |c| *c <= 32) {
        keyword = &keyword[1..];
    }
    while keyword.last().map_or(false, |c| *c <= 32) {
        keyword = &keyword[..keyword.len() - 1];
    }
    let key: Vec<u16> = keyword.iter().copied().map(lower).collect();
    for item in parser.buffer[1..].split(|c| *c == 59) {
        let equal = item.iter().position(|c| *c == 61).unwrap();
        if item[..equal] == key {
            return Some(item[equal + 1..].to_vec());
        }
    }
    None
}

/// ULocale.getBaseName(String) deliberately returns the original spelling when
/// there is no '@'. Bundle names like timezoneTypes must not be lowercased.
pub fn base_name(input: &[u16]) -> Vec<u16> {
    if input.contains(&64) {
        normalized_base(input)
    } else {
        input.to_vec()
    }
}
