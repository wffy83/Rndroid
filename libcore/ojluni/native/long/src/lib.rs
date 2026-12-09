/*
 * Copyright (c) 1994, 2021, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation. Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! Long's stateless numeric conversion; no Java class initialization or VM dependency.

extern "C" {
    fn u_digit(codepoint: i32, radix: i8) -> i32;
}

/// Exact synchronous parse failure facts. The Android caller creates the
/// original NumberFormatException through its shared Throwable owner; no
/// arbitrary native error string is classified as that exception.
pub enum ParseLongError {
    /// Original NumberFormatException detail String.
    NumberFormat(Vec<u16>),
    /// Original detail String allocation failed before Throwable construction.
    Allocation,
}

/// Original Long.toString(long), using Long.getChars' negative accumulation
/// and two-digit long/int loops. Decimal digits never consult a Locale.
pub fn decimal_string(value: i64) -> Result<Vec<u16>, std::collections::TryReserveError> {
    let mut buffer = [0u16; 20];
    let units=decimal_chars(value,&mut buffer);
    let mut result = Vec::new(); result.try_reserve_exact(units.len())?;
    result.extend_from_slice(units); Ok(result)
}

/// Same original Long.getChars body into the caller's bounded stack buffer.
/// Allows primitive StringBuilder appends to avoid creating an extra String or
/// allocation/OOME point before their original ensureCapacity operation.
pub fn decimal_chars(mut value:i64,buffer:&mut [u16;20])->&[u16]{
    let negative = value < 0;
    if !negative { value = -value; }
    let mut cursor = buffer.len();
    while value <= i64::from(i32::MIN) {
        let quotient = value / 100;
        let remainder = (quotient * 100 - value) as u16;
        value = quotient;
        cursor -= 1; buffer[cursor] = 48 + remainder % 10;
        cursor -= 1; buffer[cursor] = 48 + remainder / 10;
    }
    let mut value = value as i32;
    while value <= -100 {
        let quotient = value / 100;
        let remainder = (quotient * 100 - value) as u16;
        value = quotient;
        cursor -= 1; buffer[cursor] = 48 + remainder % 10;
        cursor -= 1; buffer[cursor] = 48 + remainder / 10;
    }
    let quotient = value / 10; let remainder = quotient * 10 - value;
    cursor -= 1; buffer[cursor] = (48 + remainder) as u16;
    if quotient < 0 { cursor -= 1; buffer[cursor] = (48 - quotient) as u16; }
    if negative { cursor -= 1; buffer[cursor] = 45; }
    &buffer[cursor..]
}

fn parse_error(prefix: &str, input: &[u16], suffix: &str) -> ParseLongError {
    let mut message = Vec::new();
    let Some(length) = prefix.len().checked_add(input.len())
        .and_then(|length| length.checked_add(suffix.len())) else {
        return ParseLongError::Allocation;
    };
    if message.try_reserve_exact(length).is_err() { return ParseLongError::Allocation; }
    message.extend(prefix.encode_utf16());
    message.extend_from_slice(input);
    message.extend(suffix.encode_utf16());
    ParseLongError::NumberFormat(message)
}

/// Original Long.parseLong(String,radix), including null/radix order,
/// per-UTF16-unit Character.digit and signed negative accumulation.
/// This remains a stateless original Long primitive, not a caller-local parser.
pub fn parse_radix(input: Option<&[u16]>, radix: i32) -> Result<i64, ParseLongError> {
    let Some(input) = input else {
        return Err(parse_error("Cannot parse null string", &[], ""));
    };
    if radix < 2 {
        return Err(parse_error(&format!("radix {radix} less than Character.MIN_RADIX"), &[], ""));
    }
    if radix > 36 {
        return Err(parse_error(&format!("radix {radix} greater than Character.MAX_RADIX"), &[], ""));
    }
    let failure = || {
        let suffix = if radix == 10 { "\"".to_owned() }
            else { format!("\" under radix {radix}") };
        parse_error("For input string: \"", input, &suffix)
    };
    let Some(first) = input.first().copied() else { return Err(failure()); };
    let mut index = 0;
    let mut negative = false;
    let mut limit = -i64::MAX;
    if first < 48 {
        if first == 45 { negative = true; limit = i64::MIN; }
        else if first != 43 { return Err(failure()); }
        if input.len() == 1 { return Err(failure()); }
        index += 1;
    }
    let multmin = limit / i64::from(radix);
    let mut result = 0_i64;
    while index < input.len() {
        // Character.digit(char,int), not codePointAt or a locale digit map.
        let digit = i64::from(unsafe { u_digit(i32::from(input[index]), radix as i8) });
        index += 1;
        if digit < 0 || result < multmin { return Err(failure()); }
        result *= i64::from(radix);
        if result < limit + digit { return Err(failure()); }
        result -= digit;
    }
    Ok(if negative { result } else { -result })
}

/// The CharSequence range overload consumed by UUID.fromStringJava11. UUID has already proved
/// these bounds by finding its four separators; this internal call never substitutes substring
/// parsing, whose NumberFormatException text and failure index are different.
pub fn parse_uuid_range(input: &[u16], begin: usize, end: usize, radix: i32)
    -> Result<i64, ParseLongError> {
    assert!(begin <= end && end <= input.len(), "UUID's validated Long range");
    if !(2..=36).contains(&radix) { return parse_radix(Some(&input[begin..end]), radix); }
    if begin == end { return Err(parse_error("", &[], "")); }
    let failure = |index| parse_error(&format!("Error at index {} in: \"", index - begin),
        &input[begin..end], "\"");
    let mut index = begin;
    let mut negative = false;
    let mut limit = -i64::MAX;
    if input[index] < 48 {
        if input[index] == 45 { negative = true; limit = i64::MIN; }
        else if input[index] != 43 { return Err(failure(index)); }
        index += 1;
    }
    if index >= end { return Err(failure(index)); }
    let multmin = limit / i64::from(radix);
    let mut result = 0_i64;
    while index < end {
        let digit = i64::from(unsafe { u_digit(i32::from(input[index]), radix as i8) });
        if digit < 0 || result < multmin { return Err(failure(index)); }
        result *= i64::from(radix);
        if result < limit + digit { return Err(failure(index)); }
        index += 1;
        result -= digit;
    }
    Ok(if negative { result } else { -result })
}

/// Long.decode's original sign/radix prefix and NumberFormat-only retry. This is the Long
/// owner, shared by UUID's Java-8 branch, not another hexadecimal parser in its consumer.
pub fn decode(input: &[u16]) -> Result<i64, ParseLongError> {
    if input.is_empty() { return Err(parse_error("Zero length string", &[], "")); }
    let negative = input[0] == 45;
    let mut index = usize::from(negative || input[0] == 43);
    let mut radix = 10;
    if input[index..].starts_with(&[48, 120]) || input[index..].starts_with(&[48, 88]) {
        index += 2; radix = 16;
    } else if input[index..].starts_with(&[35]) {
        index += 1; radix = 16;
    } else if input[index..].starts_with(&[48]) && input.len() > index + 1 {
        index += 1; radix = 8;
    }
    if input[index..].starts_with(&[45]) || input[index..].starts_with(&[43]) {
        return Err(parse_error("Sign character in wrong position", &[], ""));
    }
    match parse_radix(Some(&input[index..]), radix) {
        Ok(value) => Ok(if negative { value.wrapping_neg() } else { value }),
        Err(ParseLongError::NumberFormat(_)) => {
            let mut constant = Vec::new();
            if constant.try_reserve_exact(input.len() - index + usize::from(negative)).is_err() {
                return Err(ParseLongError::Allocation);
            }
            if negative { constant.push(45); }
            constant.extend_from_slice(&input[index..]);
            parse_radix(Some(&constant), radix)
        }
        Err(error) => Err(error),
    }
}

/// Long.parseLong(String, 10) for a nonnull input whose caller catches NumberFormatException.
/// None is only that caught numeric failure, not a filesystem/substring/allocation exception.
/// No trimming, surrogate combining, unsigned acceptance or saturation is performed.
pub fn parse_decimal(input: &[u16]) -> Option<i64> {
    let mut index = 0;
    let mut limit = -i64::MAX;
    let mut negative = false;
    let first = *input.first()?;
    if first < 48 {
        if first == 45 {
            negative = true;
            limit = i64::MIN;
        } else if first != 43 {
            return None;
        }
        if input.len() == 1 {
            return None;
        }
        index += 1;
    }
    let multmin = limit / 10;
    let mut result = 0_i64;
    while index < input.len() {
        let unit = input[index];
        // Original Character.digit(char, 10): ASCII gates, then its existing ICU peer.
        let digit = i64::from(if (0x30..=0x39).contains(&unit) {
            i32::from(unit - 0x30)
        } else if unit < 128 {
            -1
        } else {
            unsafe { u_digit(i32::from(unit), 10) }
        });
        index += 1;
        if digit < 0 || result < multmin {
            return None;
        }
        result *= 10;
        if result < limit + digit {
            return None;
        }
        result -= digit;
    }
    Some(if negative { result } else { -result })
}

/// Append the locale-independent Long decimal spelling into caller-reserved UTF-16 storage.
/// The caller reserves 20 extra units (including a possible sign) before invoking this.
pub fn append_decimal(output: &mut Vec<u16>, value: i64) {
    let mut buffer = [0_u16; 20];
    output.extend_from_slice(decimal_chars(value,&mut buffer));
}
