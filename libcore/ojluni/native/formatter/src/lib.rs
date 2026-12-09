// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android Formatter's reached String/literal and locale-aware Integer-decimal paths.
//! Non-US grouping and other conversions remain explicit Native diagnostics.

#[cfg(not(native_framework_libcore))]
extern crate self as native_formatter_strings;
#[cfg(not(native_framework_libcore))]
extern crate native_decimal_format_data_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_locale_data_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod localized;
pub use localized::{format_locale_integers, LocaleIntegerError, LocaleIntegerOutcome};

/// Parsing/printing failure, distinguished from an unimplemented Formatter branch.
#[derive(Debug)]
pub enum Error {
    /// Original parse/format failure in the implemented branch.
    Format(String),
    /// This input requires a different Formatter conversion or non-ASCII numeric parser.
    OutsideCurrentPath,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Format(value) => f.write_str(value),
            Self::OutsideCurrentPath => f.write_str("Formatter conversion outside the current Native path") }
    }
}
impl std::error::Error for Error {}
fn invalid(value: impl Into<String>) -> Error { Error::Format(value.into()) }
enum Part { Literal(usize, usize), Spec(Spec) }
struct Spec { index: i32, flags: Vec<u16>, width: i32, precision: i32, conversion: u16 }
impl Spec {
    fn flags_spelling(&self) -> String {
        "-#+ 0,(<".chars().filter(|ch| self.flags.contains(&(*ch as u16))).collect()
    }
    fn spelling(&self) -> String {
        let mut value = String::from("%");
        for ch in "-#+ 0,(<".encode_utf16() { if self.flags.contains(&ch) { value.push(char::from_u32(ch as u32).unwrap()); } }
        if self.index > 0 { value.push_str(&format!("{}$", self.index)); }
        if self.width != -1 { value.push_str(&self.width.to_string()); }
        if self.precision != -1 { value.push_str(&format!(".{}", self.precision)); }
        value.push(char::from_u32(self.conversion as u32).unwrap());
        value
    }
}
fn peek(value: &[u16], at: usize) -> Result<u16, Error> {
    value.get(at).copied().ok_or_else(|| invalid("UnknownFormatConversionException: End of String"))
}
fn digit(ch: u16) -> bool { (48..=57).contains(&ch) }
fn number(value: &[u16], at: &mut usize) -> i32 {
    let start = *at;
    while value.get(*at).map_or(false, |ch| digit(*ch)) { *at += 1; }
    // Android catches NumberFormatException with assertions disabled, retaining -1 on overflow.
    String::from_utf16_lossy(&value[start..*at]).parse().unwrap_or(-1)
}
fn parse(value: &[u16]) -> Result<Vec<Part>, Error> {
    let mut parts = Vec::new();
    let mut at = 0;
    while at < value.len() {
        if value[at] != 37 {
            let start = at;
            while at < value.len() && value[at] != 37 { at += 1; }
            parts.push(Part::Literal(start, at)); continue;
        }
        at += 1;
        let mut s = Spec { index: 0, flags: Vec::new(), width: -1, precision: -1, conversion: 0 };
        let mut width_seen = false;
        if digit(peek(value, at)?) {
            let start = at;
            let n = number(value, &mut at);
            if peek(value, at)? == 36 { s.index = n; at += 1; }
            else if value[start] == 48 { at = start; }
            else { s.width = n; width_seen = true; }
        }
        while !width_seen && ",-(+# 0<".encode_utf16().any(|ch| ch == peek(value, at).unwrap_or(0)) {
            let flag = value[at]; at += 1;
            if s.flags.contains(&flag) { return Err(invalid(format!("DuplicateFormatFlagsException: {}", char::from_u32(flag as u32).unwrap()))); }
            s.flags.push(flag);
        }
        if s.flags.contains(&60) { s.index = -1; }
        if !width_seen && digit(peek(value, at)?) { s.width = number(value, &mut at); }
        if peek(value, at)? == 46 {
            at += 1;
            let ch = peek(value, at)?;
            if !digit(ch) { return Err(invalid(format!("IllegalFormatPrecisionException: {ch}"))); }
            s.precision = number(value, &mut at);
        }
        s.conversion = peek(value, at)?; at += 1;
        match s.conversion {
            115 => {
                if s.width == -1 && s.flags.contains(&45) { return Err(invalid(format!("MissingFormatWidthException: {}", s.spelling()))); }
                for flag in [43, 32, 48, 44, 40] {
                    if s.flags.contains(&flag) { return Err(invalid(format!("FormatFlagsConversionMismatchException: {} != s", char::from_u32(flag as u32).unwrap()))); }
                }
            },
            100 => {
                // FormatSpecifier.checkInteger/checkNumeric run while parsing ALL specs,
                // before argument lookup or any printing.
                if s.width < -1 { return Err(invalid(format!("IllegalFormatWidthException: {}", s.width))); }
                if s.precision < -1 { return Err(invalid(format!("IllegalFormatPrecisionException: {}", s.precision))); }
                if s.width == -1 && (s.flags.contains(&45) || s.flags.contains(&48)) {
                    return Err(invalid(format!("MissingFormatWidthException: {}", s.spelling())));
                }
                if (s.flags.contains(&43) && s.flags.contains(&32))
                    || (s.flags.contains(&45) && s.flags.contains(&48)) {
                    return Err(invalid(format!("IllegalFormatFlagsException: {}", s.flags_spelling())));
                }
                if s.precision != -1 { return Err(invalid(format!("IllegalFormatPrecisionException: {}", s.precision))); }
                if s.flags.contains(&35) { return Err(invalid("FormatFlagsConversionMismatchException: # != d")); }
            },
            37 | 110 => {
                s.index = -2;
                if s.precision != -1 { return Err(invalid(format!("IllegalFormatPrecisionException: {}", s.precision))); }
                if s.conversion == 110 && s.width != -1 { return Err(invalid(format!("IllegalFormatWidthException: {}", s.width))); }
                if s.flags.iter().any(|flag| *flag != 45 || s.conversion == 110) {
                    return Err(invalid(format!("IllegalFormatFlagsException: {}", String::from_utf16_lossy(&s.flags))));
                }
                if s.width == -1 && s.flags.contains(&45) { return Err(invalid(format!("MissingFormatWidthException: {}", s.spelling()))); }
            },
            _ => return Err(Error::OutsideCurrentPath),
        }
        parts.push(Part::Spec(s));
    }
    Ok(parts)
}
/// Original parse-all-before-print order, independent ordinary/explicit/previous indices,
/// nullable String values, precision-before-padding and literal preservation. No recursive expansion.
pub fn format_lowercase_strings(format: &[u16], arguments: &[Option<&[u16]>]) -> Result<Vec<u16>, Error> {
    let arguments: Vec<_> = arguments.iter().copied().map(Argument::String).collect();
    format_arguments(format, &arguments, 48, true)
}

/// Original Integer decimal formatting with the explicitly selected Locale.US constructor.
/// This does not select the default locale or substitute US symbols for another locale.
/// Supported conversions are d/s/%/n; unsupported conversions remain Native diagnostics.
pub fn format_us_integers(format: &[u16], arguments: &[Option<i32>]) -> Result<Vec<u16>, Error> {
    let arguments: Vec<_> = arguments.iter().copied().map(Argument::Integer).collect();
    format_arguments(format, &arguments, 48, true)
}

enum Argument<'a> { String(Option<&'a [u16]>), Integer(Option<i32>) }

fn decimal(value: i32, spec: &Spec, zero: u16, us_grouping: bool) -> Result<Vec<u16>, Error> {
    if spec.flags.contains(&44) && !us_grouping { return Err(Error::OutsideCurrentPath); }
    let negative = value < 0;
    let parentheses = negative && spec.flags.contains(&40);
    // The original Integer overload widens to long before decimal printing.
    let digits = i64::from(value).abs().to_string();
    let mut magnitude = Vec::new();
    for (index, digit) in digits.bytes().enumerate() {
        // Original Java char cast, including wraparound; signs and literals are not localized.
        magnitude.push(zero.wrapping_add(u16::from(digit - b'0')));
        if spec.flags.contains(&44) && index + 1 != digits.len()
            && (digits.len() - index - 1) % 3 == 0 { magnitude.push(44); }
    }
    let mut result = Vec::new();
    if negative { result.push(if parentheses { 40 } else { 45 }); }
    else if spec.flags.contains(&43) { result.push(43); }
    else if spec.flags.contains(&32) { result.push(32); }
    let width = i64::from(spec.width) - i64::from(parentheses);
    if spec.flags.contains(&48) {
        let padding = (width - result.len() as i64 - magnitude.len() as i64).max(0) as usize;
        result.extend(std::iter::repeat(zero).take(padding));
    }
    result.extend(magnitude);
    if parentheses { result.push(41); }
    Ok(result)
}

fn format_arguments(format: &[u16], arguments: &[Argument<'_>], zero: u16, us_grouping: bool) -> Result<Vec<u16>, Error> {
    let parts = parse(format)?;
    let (mut last, mut ordinary) = (-1_i32, -1_i32);
    let mut output = Vec::new();
    for part in parts {
        let s = match part { Part::Literal(start, end) => { output.extend_from_slice(&format[start..end]); continue; }, Part::Spec(s) => s };
        let text = if s.index == -2 {
            if s.conversion == 37 { vec![37] } else { vec![10] }
        } else {
            match s.index { -1 => {}, 0 => { ordinary += 1; last = ordinary; }, index => last = index - 1 }
            let argument = if last >= 0 { arguments.get(last as usize) } else { None }
                .ok_or_else(|| invalid(format!("MissingFormatArgumentException: {}", s.spelling())))?;
            if s.conversion == 115 && s.flags.contains(&35) {
                return Err(invalid("FormatFlagsConversionMismatchException: # != s"));
            }
            let mut text = match (s.conversion, argument) {
                (100, Argument::Integer(Some(value))) => decimal(*value, &s, zero, us_grouping)?,
                (100, Argument::String(Some(_))) => return Err(invalid("IllegalFormatConversionException: d != java.lang.String")),
                (_, Argument::String(None) | Argument::Integer(None)) => vec![110, 117, 108, 108],
                (_, Argument::String(Some(value))) => value.to_vec(),
                (_, Argument::Integer(Some(value))) => value.to_string().to_utf16_vec(),
            };
            if s.precision >= 0 && (s.precision as usize) < text.len() { text.truncate(s.precision as usize); }
            text
        };
        let spaces = (s.width as i64 - text.len() as i64).max(0) as usize;
        if !s.flags.contains(&45) { output.extend(std::iter::repeat(32).take(spaces)); }
        output.extend(text);
        if s.flags.contains(&45) { output.extend(std::iter::repeat(32).take(spaces)); }
    }
    Ok(output)
}
