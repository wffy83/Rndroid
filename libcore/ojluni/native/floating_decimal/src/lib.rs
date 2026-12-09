// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 FloatingDecimal output and input paths, without VM/TLS machinery.
//! Control/rounding follows jdk/internal/math/FloatingDecimal.java dtoa/getChars. BigUint
//! replaces only FDBigInteger arithmetic/normalization, not the original stopping rules.

#[cfg(not(native_framework_libcore))]
extern crate self as native_floating_decimal;

/// Original String-result/image fields for actual platform Float consumers.
#[cfg(target_os="android")]
pub mod string_result;
use num_bigint::BigUint;
use std::cmp::Ordering;
mod parse;
/// Original Float.parseFloat lexical/rounding path with its actual UTF-16
/// NumberFormatException payload. No Throwable owner is linked into this pure
/// arithmetic rlib; the original core-oj SDK constructor adopts that error.
pub fn parse_float_utf16(input: &[u16]) -> Result<f32, Vec<u16>> {
    parse::parse_float_utf16(input)
}
/// Double's same shared FloatingDecimal grammar and exact original UTF-16 failure payload.
pub fn parse_double_utf16(input: &[u16]) -> Result<f64, Vec<u16>> {
    parse::parse_double_utf16(input)
}

/// Original NumberFormatException message for a valid Rust string input.
#[derive(Debug)]
pub struct NumberFormat(pub String);

impl std::fmt::Display for NumberFormat {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for NumberFormat {}

fn number_format(input: &str, code: i32) -> NumberFormat {
    NumberFormat(match code {
        1 => "empty String".to_owned(),
        2 => "multiple points".to_owned(),
        _ => format!("For input string: \"{}\"", input.trim_matches(|c| c <= '\u{20}')),
    })
}

/// Original Float.parseFloat for platform callers with a valid Rust string.
pub fn parse(input: &str) -> Result<f32, NumberFormat> {
    parse::parse(input).map_err(|code| number_format(input, code))
}

/// Original Double.parseDouble for platform callers with a valid Rust string.
pub fn parse_double(input: &str) -> Result<f64, NumberFormat> {
    parse::parse_double(input).map_err(|code| number_format(input, code))
}

/// Original Float.toString with Java rounding and exponent spelling.
pub fn to_string(value: f32) -> String {
    float_to_string(value.to_bits())
}

/// Original Double.toString with Java rounding and exponent spelling.
pub fn to_string_double(value: f64) -> String {
    double_to_string(value.to_bits())
}

fn five_bits(power: i32) -> i32 {
    if power == 0 { 0 }
    else if power < 27 { (64 - 5_u64.pow(power as u32).leading_zeros()) as i32 }
    else { power * 3 }
}

// The int and long paths intentionally retain Java overflow and strict high comparison;
// the FDBigInteger path below has a different (inclusive) comparison in the AOSP source.
macro_rules! small_digits {
    ($ty:ty, $fract:expr, $b5:expr, $b2:expr, $s5:expr, $s2:expr,
        $m5:expr, $m2:expr, $exponent:ident, $digits:ident, $compatible:expr) => {{
        let mut b = ($fract as $ty).wrapping_mul((5 as $ty).pow($b5 as u32)) << $b2;
        let s = (5 as $ty).pow($s5 as u32) << $s2;
        let mut m = (5 as $ty).pow($m5 as u32) << $m2;
        let tens = s * 10;
        let mut q = b / s;
        b = 10 * (b % s);
        m = m.wrapping_mul(10);
        let mut low = b < m;
        let mut high = b.wrapping_add(m) > tens;
        if q == 0 && !high { $exponent -= 1; }
        else { $digits.push(q as u8); }
        if !$compatible || !(-3..8).contains(&$exponent) { low = false; high = false; }
        while !low && !high {
            q = b / s;
            b = 10 * (b % s);
            m = m.wrapping_mul(10);
            if m > 0 {
                low = b < m;
                high = b.wrapping_add(m) > tens;
            } else { low = true; high = true; }
            $digits.push(q as u8);
        }
        (low, high, b.wrapping_shl(1).wrapping_sub(tens).cmp(&0))
    }};
}

fn pow52(five: i32, two: i32) -> BigUint {
    BigUint::from(5_u8).pow(five as u32) << two as usize
}

fn quotient_iteration(b: &mut BigUint, s: &BigUint) -> u8 {
    // Each quotient is one decimal digit; mathematical division does not need the
    // original FDBigInteger word-normalization bias (a private implementation detail).
    let words = (&*b / s).to_u32_digits();
    let q = words.first().copied().unwrap_or(0) as u8;
    *b %= s;
    *b *= 10_u8;
    q
}

fn digits(mut fract: u64, bin_exp: i32, significant: i32, compatible: bool) -> (Vec<u8>, i32) {
    let tail_zeros = fract.trailing_zeros() as i32;
    let fract_bits = 53 - tail_zeros;
    let tiny = 0.max(fract_bits - bin_exp - 1);
    if (-21..=62).contains(&bin_exp) && tiny == 0 {
        let mut insignificant = 0;
        let p2 = bin_exp - significant - 1;
        if bin_exp > significant && p2 > 1 && p2 < 64 {
            let mut value = 1_u64 << p2;
            while value >= 10 { value /= 10; insignificant += 1; }
        }
        let mut value = if bin_exp >= 52 { fract << (bin_exp - 52) }
            else { fract >> (52 - bin_exp) };
        let scale = 10_u64.pow(insignificant);
        let residue = value % scale;
        value /= scale;
        if insignificant != 0 && residue >= scale / 2 { value += 1; }
        let text = value.to_string();
        let exponent = text.len() as i32 + insignificant as i32;
        return (text.trim_end_matches('0').bytes().map(|v| v - b'0').collect(), exponent);
    }
    let d2 = f64::from_bits(0x3ff0_0000_0000_0000 | (fract & 0x000f_ffff_ffff_ffff));
    // Keep the original non-fused operations and exponent estimate, including discarded
    // leading zero handling below; using log10/shortest formatting changes float results.
    #[allow(clippy::approx_constant)] // Exact API-34 estimate coefficient, not Rust LOG10_2.
    let mut exponent = ((d2 - 1.5) * 0.289529654 + 0.176091259
        + f64::from(bin_exp) * 0.301029995663981).floor() as i32;
    let b5 = 0.max(-exponent);
    let mut b2 = b5 + tiny + bin_exp;
    let s5 = 0.max(exponent);
    let mut s2 = s5 + tiny;
    let m5 = b5;
    let mut m2 = b2 - significant;
    fract >>= tail_zeros;
    b2 -= fract_bits - 1;
    let common = b2.min(s2);
    b2 -= common;
    s2 -= common;
    m2 -= common;
    if fract_bits == 1 { m2 -= 1; }
    if m2 < 0 { b2 -= m2; s2 -= m2; m2 = 0; }
    let b_bits = fract_bits + b2 + five_bits(b5);
    let ten_s_bits = s2 + 1 + five_bits(s5 + 1);
    let mut digits = Vec::with_capacity(12);
    let (low, high, difference) = if b_bits < 32 && ten_s_bits < 32 {
        small_digits!(i32, fract, b5, b2, s5, s2, m5, m2, exponent, digits, compatible)
    } else if b_bits < 64 && ten_s_bits < 64 {
        small_digits!(i64, fract, b5, b2, s5, s2, m5, m2, exponent, digits, compatible)
    } else {
        let s = pow52(s5, s2);
        let mut b = BigUint::from(fract) * pow52(b5, b2);
        let mut m = pow52(m5 + 1, m2 + 1);
        let tens = pow52(s5 + 1, s2 + 1);
        let q = quotient_iteration(&mut b, &s);
        let mut low = b < m;
        let mut high = &b + &m >= tens;
        if q == 0 && !high { exponent -= 1; } else { digits.push(q); }
        if !compatible || !(-3..8).contains(&exponent) { low = false; high = false; }
        while !low && !high {
            digits.push(quotient_iteration(&mut b, &s));
            m *= 10_u8;
            low = b < m;
            high = &b + &m >= tens;
        }
        (low, high, (b << 1_usize).cmp(&tens))
    };
    exponent += 1;
    if high && (!low || difference == Ordering::Greater
        || (difference == Ordering::Equal && digits[digits.len() - 1] & 1 != 0)) {
        let mut i = digits.len() - 1;
        while digits[i] == 9 && i > 0 { digits[i] = 0; i -= 1; }
        if digits[i] == 9 { digits[0] = 1; exponent += 1; }
        else { digits[i] += 1; }
    }
    (digits, exponent)
}

/// Original Float formatting, shared with Arrays and its original API output.
pub fn float_to_string(bits: u32) -> String {
    let negative = bits >> 31 != 0;
    let mut fract = bits & 0x007f_ffff;
    let mut exponent = ((bits >> 23) & 0xff) as i32;
    if exponent == 255 {
        return if fract != 0 { "NaN" } else if negative { "-Infinity" }
            else { "Infinity" }.to_owned();
    }
    let significant;
    if exponent == 0 {
        if fract == 0 { return if negative { "-0.0" } else { "0.0" }.to_owned(); }
        let leading = fract.leading_zeros();
        let shift = leading - 8;
        fract <<= shift;
        exponent = 1 - shift as i32;
        significant = 32 - leading as i32;
    } else { fract |= 1 << 23; significant = 24; }
    let (digits, exponent) = digits(u64::from(fract) << 29, exponent - 127, significant, true);
    get_chars(negative, digits, exponent)
}

/// Original Double formatting, shared by platform Rust callers and the API output.
pub fn double_to_string(bits: u64) -> String {
    let negative = bits >> 63 != 0;
    let mut fract = bits & 0x000f_ffff_ffff_ffff;
    let mut exponent = ((bits >> 52) & 0x7ff) as i32;
    if exponent == 0x7ff {
        return if fract != 0 { "NaN" } else if negative { "-Infinity" }
            else { "Infinity" }.to_owned();
    }
    let significant;
    if exponent == 0 {
        if fract == 0 { return if negative { "-0.0" } else { "0.0" }.to_owned(); }
        let leading = fract.leading_zeros();
        let shift = leading - 11;
        fract <<= shift;
        exponent = 1 - shift as i32;
        significant = 64 - leading as i32;
    } else { fract |= 1 << 52; significant = 53; }
    let (digits, exponent) = digits(fract, exponent - 1023, significant, true);
    get_chars(negative, digits, exponent)
}

/// FormattedFloatingDecimal's DECIMAL_FLOAT mantissa plus Formatter.addZeros.
/// The same dtoa runs in non-compatible mode, then applyPrecision rounds the
/// discarded decimal digit upward at five, rather than Rust's binary ties-to-even.
/// No locale, cache, Java ThreadLocal buffer or additional conversion engine lives here.
pub fn decimal_float(value: f64, precision: usize)
    -> Result<Vec<u16>, std::collections::TryReserveError> {
    let bits = value.to_bits();
    let negative = bits >> 63 != 0;
    let mut fraction = bits & 0x000f_ffff_ffff_ffff;
    let mut binary_exp = ((bits >> 52) & 0x7ff) as i32;
    let mut output = Vec::new();
    if value.is_nan() || value.is_infinite() {
        let text = if value.is_nan() { "NaN" } else if negative { "-Infinity" } else { "Infinity" };
        output.try_reserve(text.len())?;
        output.extend(text.encode_utf16()); return Ok(output);
    }
    let (mut digits, mut exponent) = if value == 0.0 { (vec![0], 1) } else {
        let significant;
        if binary_exp == 0 {
            let leading = fraction.leading_zeros();
            let shift = leading - 11;
            fraction <<= shift;
            binary_exp = 1 - shift as i32;
            significant = 64 - leading as i32;
        } else { fraction |= 1 << 52; significant = 53; }
        digits(fraction, binary_exp - 1023, significant, false)
    };
    let kept = i64::try_from(precision).unwrap_or(i64::MAX).saturating_add(i64::from(exponent));
    if kept >= 0 && kept < digits.len() as i64 {
        let kept = kept as usize;
        if kept == 0 {
            let round = digits[0] >= 5;
            digits.fill(0);
            if round { digits[0] = 1; exponent += 1; }
        } else if digits[kept] >= 5 {
            let mut at = kept - 1;
            while digits[at] == 9 && at > 0 { at -= 1; }
            if digits[at] == 9 { digits.fill(0); digits[0] = 1; exponent += 1; }
            else { digits[at] += 1; digits[at + 1..].fill(0); }
        } else { digits[kept..].fill(0); }
    }
    let whole = exponent.max(1) as usize;
    output.try_reserve(whole.saturating_add(precision).saturating_add(2))?;
    if negative { output.push(45); }
    if exponent > 0 {
        for at in 0..exponent as usize { output.push(48 + u16::from(digits.get(at).copied().unwrap_or(0))); }
    } else { output.push(48); }
    if precision != 0 { output.push(46); }
    for at in 0..precision {
        let index = exponent as i64 + at as i64;
        let digit = if index < 0 { 0 } else { digits.get(index as usize).copied().unwrap_or(0) };
        output.push(48 + u16::from(digit));
    }
    Ok(output)
}

// Original FloatingDecimal.BinaryToASCIIBuffer.getChars is shared by both public widths.
fn get_chars(negative: bool, digits: Vec<u8>, exponent: i32) -> String {
    let text: String = digits.iter().map(|v| char::from(b'0' + v)).collect();
    let mut result = String::with_capacity(24);
    if negative { result.push('-'); }
    if exponent > 0 && exponent < 8 {
        let before = text.len().min(exponent as usize);
        result.push_str(&text[..before]);
        if before < exponent as usize {
            result.extend(std::iter::repeat('0').take(exponent as usize - before));
            result.push_str(".0");
        } else {
            result.push('.');
            if before < text.len() { result.push_str(&text[before..]); }
            else { result.push('0'); }
        }
    } else if exponent <= 0 && exponent > -3 {
        result.push_str("0.");
        result.extend(std::iter::repeat('0').take(-exponent as usize));
        result.push_str(&text);
    } else {
        result.push_str(&text[..1]);
        result.push('.');
        if text.len() > 1 { result.push_str(&text[1..]); } else { result.push('0'); }
        result.push('E');
        result.push_str(&(exponent - 1).to_string());
    }
    result
}

/// Writes the exact ASCII Float.toString result without a trailing NUL. No Rust allocation
/// crosses the image boundary. Returns -1 for a null/undersized caller buffer.
/// # Safety
/// A non-null output must designate writable memory for capacity bytes.
pub unsafe fn native_float_to_string(bits: u32, output: *mut u8,
    capacity: usize) -> isize {
    let text = float_to_string(bits);
    if output.is_null() || capacity < text.len() { return -1; }
    std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
    text.len() as isize
}

/// Original Float.toString value projection; all conversion remains in this Framework owner.
/// # Safety
/// A non-null output designates writable storage for capacity bytes.
// API: M:java.lang.Float#toString(float)
#[no_mangle]
pub unsafe extern "C" fn native_float_sdk_to_string(bits: u32, output: *mut u8,
    capacity: usize) -> isize {
    native_float_to_string(bits, output, capacity)
}

/// The actual Double.toString caller buffer contains ASCII only, without a trailing NUL.
/// # Safety
/// A non-null output designates writable storage for capacity bytes.
// API: M:java.lang.Double#toString(double)
#[no_mangle]
pub unsafe extern "C" fn native_double_sdk_to_string(bits: u64, output: *mut u8,
    capacity: usize) -> isize {
    let text = double_to_string(bits);
    if output.is_null() || capacity < text.len() { return -1; }
    std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
    text.len() as isize
}
