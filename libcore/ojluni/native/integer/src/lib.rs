// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Integer/Long decimal input behavior, without Java boxing or exception-class machinery.
//! Character.digit(char, 10) uses the original ICU decimal digit property for non-ASCII units.
extern "C" {
    fn u_charDigitValue(codepoint: i32) -> i32;
    fn u_digit(codepoint: i32, radix: i8) -> i32;
}

fn parse(input: &[u16], min: i64, max: i64) -> Option<i64> {
    parse_radix(input, min, max, 10)
}
fn parse_radix(input: &[u16], min: i64, max: i64, radix: i32) -> Option<i64> {
    if !(2..=36).contains(&radix) { return None; }
    let first = *input.first()?;
    let negative = first == u16::from(b'-');
    let skip = usize::from(negative || first == u16::from(b'+'));
    if skip == input.len() { return None; }
    let limit = if negative { min } else { -max };
    let multmin = limit / i64::from(radix);
    let mut result = 0_i64;
    for unit in &input[skip..] {
        let digit = if (0x30..=0x39).contains(unit) { i32::from(*unit - 0x30) }
            else if radix == 10 { unsafe { u_charDigitValue(i32::from(*unit)) } }
            else { unsafe { u_digit(i32::from(*unit), radix as i8) } };
        if !(0..radix).contains(&digit) || result < multmin { return None; }
        result *= i64::from(radix);
        if result < limit + i64::from(digit) { return None; }
        result -= i64::from(digit);
    }
    Some(if negative { result } else { -result })
}

/// Signed decimal int; no whitespace trimming, Unicode normalization, or surrogate combining.
pub fn i32_from_utf16(input: &[u16]) -> Option<i32> {
    parse(input, i64::from(i32::MIN), i64::from(i32::MAX)).map(|value| value as i32)
}
/// Signed decimal long, including MIN_VALUE and the original negative accumulation boundary.
pub fn i64_from_utf16(input: &[u16]) -> Option<i64> { parse(input, i64::MIN, i64::MAX) }

/// Integer.parseInt's explicit radix, including Character.digit(char, radix), signs and overflow.
pub fn i32_radix_from_utf16(input: &[u16], radix: i32) -> Option<i32> {
    parse_radix(input, i64::from(i32::MIN), i64::from(i32::MAX), radix).map(|value| value as i32)
}

/// Integer.parseUnsignedInt(String, 10): the nine-code-unit fast path uses parseInt,
/// then the long path checks the unsigned 32-bit mask. Parsing operates on UTF-16
/// code units so Character.digit and the original sign/overflow rules remain shared.
pub fn u32_unsigned_from_utf16(input: &[u16]) -> Option<u32> {
    if input.first().copied() == Some(u16::from(b'-')) { return None; }
    if input.len() <= 9 { return i32_from_utf16(input).map(|value| value as u32); }
    let value = i64_from_utf16(input)?;
    u32::try_from(value).ok()
}
