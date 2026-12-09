// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Float input grammar from FloatingDecimal.readJavaFormatString/parseHexString. Decimal
//! conversion uses Rust's correctly rounded binary32 parser; hex uses exact BigUint shifts,
//! retaining round/sticky bits without an intermediate double or the native fenv/locale.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use num_bigint::BigUint;
pub(super) fn parse_float_utf16(input: &[u16]) -> Result<f32, Vec<u16>> {
    // String.trim removes only units <= U+0020, not Unicode whitespace.
    let start = input.iter().position(|unit| *unit > 0x20).unwrap_or(input.len());
    let end = input.iter().rposition(|unit| *unit > 0x20).map_or(start, |index| index + 1);
    let trimmed = &input[start..end];
    let parsed = String::from_utf16(trimmed).ok().map(|text| parse(&text));
    let code = match parsed { Some(Ok(value)) => return Ok(value), Some(Err(code)) => code, None => 3 };
    let message = match code {
        1 => "empty String".to_utf16_vec(),
        2 => "multiple points".to_utf16_vec(),
        _ => {
            let mut text: Vec<u16> = "For input string: \"".to_utf16_vec();
            text.extend_from_slice(trimmed);
            text.push('"' as u16); text
        }
    };
    Err(message)
}

fn digits(bytes: &[u8], index: &mut usize, hex: bool) -> usize {
    let start = *index;
    while *index < bytes.len() && if hex { bytes[*index].is_ascii_hexdigit() }
        else { bytes[*index].is_ascii_digit() } { *index += 1; }
    *index - start
}
pub(super) fn parse(input: &str) -> Result<f32, i32> {
    let input = input.trim_matches(|c| c <= '\u{20}');
    if input.is_empty() { return Err(1); }
    let unsigned = if matches!(input.as_bytes().first(), Some(b'+' | b'-')) { &input[1..] } else { input };
    let negative = input.starts_with('-');
    match unsigned {
        "NaN" => return Ok(f32::NAN),
        "Infinity" => return Ok(if negative { f32::NEG_INFINITY } else { f32::INFINITY }),
        _ => {},
    }
    let hex = unsigned.starts_with("0x") || unsigned.starts_with("0X");
    let bytes = unsigned.as_bytes();
    let mut index = if hex { 2 } else { 0 };
    let integer_start = index;
    let integer = digits(bytes, &mut index, hex);
    let mut fraction = 0;
    if bytes.get(index) == Some(&b'.') { index += 1; fraction = digits(bytes, &mut index, hex); }
    if !hex && bytes.get(index) == Some(&b'.') { return Err(2); }
    if integer + fraction == 0 { return Err(3); }
    let significand_end = index;
    let mut exponent = 0_i64;
    if bytes.get(index).map_or(false, |b| if hex { matches!(b, b'p' | b'P') } else { matches!(b, b'e' | b'E') }) {
        index += 1;
        let minus = bytes.get(index) == Some(&b'-');
        if bytes.get(index).map_or(false, |b| matches!(b, b'+' | b'-')) { index += 1; }
        let start = index;
        if digits(bytes, &mut index, false) == 0 { return Err(3); }
        for digit in &bytes[start..index] { exponent = exponent.saturating_mul(10).saturating_add(i64::from(digit - b'0')); }
        if minus { exponent = -exponent; }
    } else if hex { return Err(3); }
    let numeric_end = index;
    if bytes.get(index).map_or(false, |b| matches!(b, b'f' | b'F' | b'd' | b'D')) { index += 1; }
    if index != bytes.len() { return Err(3); }
    if !hex {
        let number = unsigned[..numeric_end].parse::<f32>().map_err(|_| 3)?;
        return Ok(if negative { -number } else { number });
    }
    let mantissa: Vec<u8> = bytes[integer_start..significand_end].iter().copied().filter(|b| *b != b'.').collect();
    let n = BigUint::parse_bytes(&mantissa, 16).expect("validated hexadecimal digits");
    let sign = if negative { 1_u32 << 31 } else { 0 };
    if n.bits() == 0 { return Ok(f32::from_bits(sign)); }
    let shift = exponent.saturating_sub((fraction as i64).saturating_mul(4));
    let power = (n.bits() as i64 - 1).saturating_add(shift);
    if power > 127 { return Ok(f32::from_bits(sign | 0x7f800000)); }
    if power < -150 { return Ok(f32::from_bits(sign)); }
    // Normal ULP is 2^(power-23), subnormal ULP is always 2^-149.
    let quantum = (power - 23).max(-149);
    let discard = quantum - shift;
    let rounded = if discard <= 0 { n << (-discard as usize) } else {
        let discard = discard as usize;
        let mut high = &n >> discard;
        let remainder = &n - (&high << discard);
        let half = BigUint::from(1_u32) << (discard - 1);
        if remainder > half || (remainder == half && high.bit(0)) { high += 1_u32; }
        high
    };
    let mut mantissa = rounded.to_u32_digits().first().copied().unwrap_or(0);
    let mut power = power.max(-126);
    if mantissa >= 1 << 24 { mantissa >>= 1; power += 1; }
    let magnitude = if mantissa < 1 << 23 { mantissa }
        else { (((power + 127) as u32) << 23) | (mantissa & 0x7fffff) };
    Ok(f32::from_bits(sign | magnitude))
}
/// # Safety
/// UTF-8 input and output bits remain live for the call. Status 1/2/3 are the original
/// empty/multiple-points/general NumberFormatException categories; no owner-local fallback.
pub unsafe fn native_float_parse(input: *const u8, length: usize, bits: *mut u32) -> i32 {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(input, length) };
    match std::str::from_utf8(bytes).map_err(|_| 3).and_then(parse) {
        Ok(value) => { *bits = value.to_bits(); 0 },
        Err(category) => category,
    }
}

// Double.parseDouble uses the same FloatingDecimal lexical grammar as Float.parseFloat,
// but rounds hexadecimal significands directly to binary64 (never through binary32).
pub(super) fn parse_double(input: &str) -> Result<f64, i32> {
    let input = input.trim_matches(|c| c <= '\u{20}');
    if input.is_empty() { return Err(1); }
    let unsigned = if matches!(input.as_bytes().first(), Some(b'+' | b'-')) { &input[1..] } else { input };
    let negative = input.starts_with('-');
    match unsigned {
        "NaN" => return Ok(f64::NAN),
        "Infinity" => return Ok(if negative { f64::NEG_INFINITY } else { f64::INFINITY }),
        _ => {},
    }
    let hex = unsigned.starts_with("0x") || unsigned.starts_with("0X");
    let bytes = unsigned.as_bytes();
    let mut index = if hex { 2 } else { 0 };
    let integer_start = index;
    let integer = digits(bytes, &mut index, hex);
    let mut fraction = 0;
    if bytes.get(index) == Some(&b'.') { index += 1; fraction = digits(bytes, &mut index, hex); }
    if !hex && bytes.get(index) == Some(&b'.') { return Err(2); }
    if integer + fraction == 0 { return Err(3); }
    let significand_end = index;
    let mut exponent = 0_i64;
    if bytes.get(index).map_or(false, |b| if hex { matches!(b, b'p' | b'P') } else { matches!(b, b'e' | b'E') }) {
        index += 1;
        let minus = bytes.get(index) == Some(&b'-');
        if bytes.get(index).map_or(false, |b| matches!(b, b'+' | b'-')) { index += 1; }
        let start = index;
        if digits(bytes, &mut index, false) == 0 { return Err(3); }
        for digit in &bytes[start..index] { exponent = exponent.saturating_mul(10).saturating_add(i64::from(digit - b'0')); }
        if minus { exponent = -exponent; }
    } else if hex { return Err(3); }
    let numeric_end = index;
    if bytes.get(index).map_or(false, |b| matches!(b, b'f' | b'F' | b'd' | b'D')) { index += 1; }
    if index != bytes.len() { return Err(3); }
    if !hex {
        let number = unsigned[..numeric_end].parse::<f64>().map_err(|_| 3)?;
        return Ok(if negative { -number } else { number });
    }
    let mantissa: Vec<u8> = bytes[integer_start..significand_end].iter().copied().filter(|b| *b != b'.').collect();
    let n = BigUint::parse_bytes(&mantissa, 16).expect("validated hexadecimal digits");
    let sign = if negative { 1_u64 << 63 } else { 0 };
    if n.bits() == 0 { return Ok(f64::from_bits(sign)); }
    let shift = exponent.saturating_sub((fraction as i64).saturating_mul(4));
    let power = (n.bits() as i64 - 1).saturating_add(shift);
    if power > 1023 { return Ok(f64::from_bits(sign | 0x7ff0_0000_0000_0000)); }
    if power < -1075 { return Ok(f64::from_bits(sign)); }
    let quantum = (power - 52).max(-1074);
    let discard = quantum - shift;
    let rounded = if discard <= 0 { n << (-discard as usize) } else {
        let discard = discard as usize;
        let mut high = &n >> discard;
        let remainder = &n - (&high << discard);
        let half = BigUint::from(1_u32) << (discard - 1);
        if remainder > half || (remainder == half && high.bit(0)) { high += 1_u32; }
        high
    };
    let mut significand = rounded.to_u64_digits().first().copied().unwrap_or(0);
    let mut power = power.max(-1022);
    if significand >= 1 << 53 { significand >>= 1; power += 1; }
    let magnitude = if significand < 1 << 52 { significand }
        else { (((power + 1023) as u64) << 52) | (significand & 0x000f_ffff_ffff_ffff) };
    Ok(f64::from_bits(sign | magnitude))
}

pub(super) fn parse_double_utf16(input: &[u16]) -> Result<f64, Vec<u16>> {
    let start = input.iter().position(|unit| *unit > 0x20).unwrap_or(input.len());
    let end = input.iter().rposition(|unit| *unit > 0x20).map_or(start, |index| index + 1);
    let trimmed = &input[start..end];
    let parsed = String::from_utf16(trimmed).ok().map(|text| parse_double(&text));
    let code = match parsed { Some(Ok(value)) => return Ok(value), Some(Err(code)) => code, None => 3 };
    Err(match code {
        1 => "empty String".to_utf16_vec(),
        2 => "multiple points".to_utf16_vec(),
        _ => {
            let mut text: Vec<u16> = "For input string: \"".to_utf16_vec();
            text.extend_from_slice(trimmed); text.push(34); text
        },
    })
}

/// # Safety
/// UTF-8 input and writable result bits remain live for the call. Status preserves the
/// original empty/multiple-points/general NumberFormatException categories.
pub unsafe fn native_double_parse(input: *const u8, length: usize, bits: *mut u64) -> i32 {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(input, length) };
    match std::str::from_utf8(bytes).map_err(|_| 3).and_then(parse_double) {
        Ok(value) => { *bits = value.to_bits(); 0 },
        Err(category) => category,
    }
}

/// Selected non-null UTF-8 String value projection of the original Float parser.
/// This transport does not represent nullable or isolated-surrogate Java String inputs.
/// # Safety
/// Input bytes and output bits remain live; null input with zero length denotes an empty buffer.
// API: M:java.lang.Float#parseFloat(String)
#[no_mangle]
pub unsafe extern "C" fn native_float_sdk_parse(input: *const u8, length: usize,
    bits: *mut u32) -> i32 {
    native_float_parse(input, length, bits)
}

/// Selected non-null UTF-8 String value projection of the original Double parser.
/// # Safety
/// Same borrowed input and writable output contract as the Float value projection.
// API: M:java.lang.Double#parseDouble(String)
#[no_mangle]
pub unsafe extern "C" fn native_double_sdk_parse(input: *const u8, length: usize,
    bits: *mut u64) -> i32 {
    native_double_parse(input, length, bits)
}
