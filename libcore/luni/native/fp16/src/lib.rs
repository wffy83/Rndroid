// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// libcore/luni/src/main/java/libcore/util/FP16.java
//   Copyright (C) 2019 The Android Open Source Project

//! Complete libcore/luni/src/main/java/libcore/util/FP16.java, in core-libart.
//! Pure binary16 arithmetic: no references, locks, callbacks or mutable statics.
//! Holding table: returned hex text / caller-owned String / value output / caller drop.
//! Private FP32 constants are compile-time values; the hidden Java constructor
//! becomes a module, without a VM object or class initialization protocol.

#[cfg(not(native_core_libart_image))]
extern crate self as native_fp16;

/// Width in bits.
pub const SIZE: i32 = 16;
/// Difference between one and its next representable value.
pub const EPSILON: u16 = 0x1400;
/// Maximum finite exponent.
pub const MAX_EXPONENT: i32 = 15;
/// Minimum normal exponent.
pub const MIN_EXPONENT: i32 = -14;
/// Lowest finite value.
pub const LOWEST_VALUE: u16 = 0xfbff;
/// Largest finite value.
pub const MAX_VALUE: u16 = 0x7bff;
/// Smallest positive normal value.
pub const MIN_NORMAL: u16 = 0x0400;
/// Smallest positive value.
pub const MIN_VALUE: u16 = 1;
/// Canonical NaN.
pub const NAN: u16 = 0x7e00;
/// Negative infinity.
pub const NEGATIVE_INFINITY: u16 = 0xfc00;
/// Negative zero.
pub const NEGATIVE_ZERO: u16 = 0x8000;
/// Positive infinity.
pub const POSITIVE_INFINITY: u16 = 0x7c00;
/// Positive zero.
pub const POSITIVE_ZERO: u16 = 0;
/// Sign offset.
pub const SIGN_SHIFT: u32 = 15;
/// Exponent offset.
pub const EXPONENT_SHIFT: u32 = 10;
/// Sign mask.
pub const SIGN_MASK: u16 = 0x8000;
/// Shifted exponent mask.
pub const SHIFTED_EXPONENT_MASK: u16 = 0x1f;
/// Fraction mask.
pub const SIGNIFICAND_MASK: u16 = 0x3ff;
/// Magnitude mask.
pub const EXPONENT_SIGNIFICAND_MASK: u16 = 0x7fff;
/// Exponent bias.
pub const EXPONENT_BIAS: i32 = 15;

fn ordered(value: u16) -> i32 {
    if value & SIGN_MASK != 0 {
        0x8000 - i32::from(value)
    } else {
        i32::from(value)
    }
}
/// Numeric less-than: NaNs are unordered; signed zeros compare alike.
pub fn less(x: u16, y: u16) -> bool {
    !is_nan(x) && !is_nan(y) && ordered(x) < ordered(y)
}
/// Numeric less-than-or-equal.
pub fn less_equals(x: u16, y: u16) -> bool {
    !is_nan(x) && !is_nan(y) && ordered(x) <= ordered(y)
}
/// Numeric greater-than.
pub fn greater(x: u16, y: u16) -> bool {
    !is_nan(x) && !is_nan(y) && ordered(x) > ordered(y)
}
/// Numeric greater-than-or-equal.
pub fn greater_equals(x: u16, y: u16) -> bool {
    !is_nan(x) && !is_nan(y) && ordered(x) >= ordered(y)
}
/// Numeric equality, distinct from Half's canonical-bit value equality.
pub fn equals(x: u16, y: u16) -> bool {
    !is_nan(x) && !is_nan(y) && (x == y || (x | y) & EXPONENT_SIGNIFICAND_MASK == 0)
}
/// Total comparison: canonical NaN last, negative zero before positive zero.
pub fn compare(x: u16, y: u16) -> i32 {
    if less(x, y) {
        return -1;
    }
    if greater(x, y) {
        return 1;
    }
    let x = if is_nan(x) { NAN } else { x } as i16;
    let y = if is_nan(y) { NAN } else { y } as i16;
    match x.cmp(&y) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}
/// Minimum, canonicalizing NaNs and choosing negative zero.
pub fn min(x: u16, y: u16) -> u16 {
    if is_nan(x) || is_nan(y) {
        return NAN;
    }
    if x & EXPONENT_SIGNIFICAND_MASK == 0 && y & EXPONENT_SIGNIFICAND_MASK == 0 {
        return if x & SIGN_MASK != 0 { x } else { y };
    }
    if ordered(x) < ordered(y) {
        x
    } else {
        y
    }
}
/// Maximum, canonicalizing NaNs and choosing positive zero.
pub fn max(x: u16, y: u16) -> u16 {
    if is_nan(x) || is_nan(y) {
        return NAN;
    }
    if x & EXPONENT_SIGNIFICAND_MASK == 0 && y & EXPONENT_SIGNIFICAND_MASK == 0 {
        return if x & SIGN_MASK != 0 { y } else { x };
    }
    if ordered(x) > ordered(y) {
        x
    } else {
        y
    }
}
/// Infinity predicate.
pub fn is_infinite(h: u16) -> bool {
    h & EXPONENT_SIGNIFICAND_MASK == POSITIVE_INFINITY
}
/// NaN predicate, including both signs and signaling NaNs.
pub fn is_nan(h: u16) -> bool {
    h & EXPONENT_SIGNIFICAND_MASK > POSITIVE_INFINITY
}
/// Normal finite predicate, excluding zeros and subnormals.
pub fn is_normalized(h: u16) -> bool {
    h & POSITIVE_INFINITY != 0 && h & POSITIVE_INFINITY != POSITIVE_INFINITY
}
fn quiet(result: u32) -> u16 {
    if is_nan(result as u16) {
        (result | u32::from(NAN)) as u16
    } else {
        result as u16
    }
}
/// Round to nearest integer, ties to even; preserve/quiet the original NaN payload.
pub fn rint(h: u16) -> u16 {
    let bits = u32::from(h);
    let abs = bits & 0x7fff;
    let mut result = bits;
    if abs < 0x3c00 {
        result &= 0x8000;
        if abs > 0x3800 {
            result |= 0x3c00;
        }
    } else if abs < 0x6400 {
        let exp = 25 - (abs >> 10);
        let mask = (1 << exp) - 1;
        result += (1 << (exp - 1)) - (!(abs >> exp) & 1);
        result &= !mask;
    }
    quiet(result)
}
/// Round toward positive infinity and quiet signaling NaNs.
pub fn ceil(h: u16) -> u16 {
    let bits = u32::from(h);
    let abs = bits & 0x7fff;
    let mut result = bits;
    if abs < 0x3c00 {
        result &= 0x8000;
        if bits >> 15 == 0 && abs != 0 {
            result |= 0x3c00;
        }
    } else if abs < 0x6400 {
        let mask = (1 << (25 - (abs >> 10))) - 1;
        if bits >> 15 == 0 {
            result += mask;
        }
        result &= !mask;
    }
    quiet(result)
}
/// Round toward negative infinity and quiet signaling NaNs.
pub fn floor(h: u16) -> u16 {
    let bits = u32::from(h);
    let abs = bits & 0x7fff;
    let mut result = bits;
    if abs < 0x3c00 {
        result &= 0x8000;
        if bits > 0x8000 {
            result |= 0x3c00;
        }
    } else if abs < 0x6400 {
        let mask = (1 << (25 - (abs >> 10))) - 1;
        if bits >> 15 != 0 {
            result += mask;
        }
        result &= !mask;
    }
    quiet(result)
}
/// Truncate toward zero. Unlike rint/ceil/floor, the original does not quiet NaNs.
pub fn trunc(h: u16) -> u16 {
    let bits = u32::from(h);
    let abs = bits & 0x7fff;
    if abs < 0x3c00 {
        (bits & 0x8000) as u16
    } else if abs < 0x6400 {
        (bits & !((1 << (25 - (abs >> 10))) - 1)) as u16
    } else {
        h
    }
}
/// Original widening conversion, quieting signaling NaNs with sign/payload intact.
pub fn to_float(value: u16) -> f32 {
    let bits = u32::from(value);
    let sign = bits & 0x8000;
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = bits & 0x3ff;
    let mut out_exponent = 0;
    let mut out_mantissa = 0;
    if exponent == 0 {
        if mantissa != 0 {
            let value = f32::from_bits((126 << 23) + mantissa) - f32::from_bits(126 << 23);
            return if sign == 0 { value } else { -value };
        }
    } else {
        out_mantissa = mantissa << 13;
        if exponent == 0x1f {
            out_exponent = 0xff;
            if out_mantissa != 0 {
                out_mantissa |= 0x400000;
            }
        } else {
            out_exponent = exponent + 112;
        }
    }
    f32::from_bits((sign << 16) | (out_exponent << 23) | out_mantissa)
}
/// Original nearest-even narrowing, including gradual underflow and signed NaNs.
pub fn to_half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = bits >> 31;
    let mut exponent = ((bits >> 23) & 0xff) as i32;
    let mut mantissa = bits & 0x7fffff;
    let mut out_exponent = 0;
    let mut out_mantissa = 0;
    if exponent == 0xff {
        out_exponent = 0x1f;
        if mantissa != 0 {
            out_mantissa = 0x200;
        }
    } else {
        exponent = exponent - 127 + 15;
        if exponent >= 0x1f {
            out_exponent = 0x1f;
        } else if exponent <= 0 {
            if exponent >= -10 {
                mantissa |= 0x800000;
                let shift = (14 - exponent) as u32;
                out_mantissa = mantissa >> shift;
                let low = mantissa & ((1 << shift) - 1);
                let halfway = 1 << (shift - 1);
                if low + (out_mantissa & 1) > halfway {
                    out_mantissa += 1;
                }
            }
        } else {
            out_exponent = exponent as u32;
            out_mantissa = mantissa >> 13;
            if (mantissa & 0x1fff) + (out_mantissa & 1) > 0x1000 {
                out_mantissa += 1;
            }
        }
    }
    ((sign << 15) | ((out_exponent << 10) + out_mantissa)) as u16
}
/// Format the original hex spelling into fixed caller storage without allocating.
/// The original unpadded significand and runs of at least two trailing zeroes
/// are preserved; this is deliberately not standard IEEE hexadecimal formatting.
/// Returns the used ASCII length (at most 13 bytes); no storage is retained.
pub fn format_hex(h: u16, output: &mut [u8; 16]) -> usize {
    fn append(output: &mut [u8; 16], used: &mut usize, text: &[u8]) {
        output[*used..*used + text.len()].copy_from_slice(text);
        *used += text.len();
    }
    let exponent = (h >> EXPONENT_SHIFT) & SHIFTED_EXPONENT_MASK;
    let mantissa = h & SIGNIFICAND_MASK;
    let mut used = 0;
    if exponent == 0x1f && mantissa != 0 {
        append(output, &mut used, b"NaN");
        return used;
    }
    if h & SIGN_MASK != 0 {
        append(output, &mut used, b"-");
    }
    if exponent == 0x1f {
        append(output, &mut used, b"Infinity");
        return used;
    }
    if exponent == 0 && mantissa == 0 {
        append(output, &mut used, b"0x0.0p0");
        return used;
    }
    append(
        output,
        &mut used,
        if exponent == 0 { b"0x0." } else { b"0x1." },
    );
    let mut fraction = [0_u8; 3];
    let mut count = 0;
    let mut started = false;
    for shift in [8, 4, 0] {
        let digit = ((mantissa >> shift) & 15) as u8;
        if started || digit != 0 || shift == 0 {
            started = true;
            fraction[count] = b"0123456789abcdef"[usize::from(digit)];
            count += 1;
        }
    }
    if count >= 2 && fraction[count - 2..count] == *b"00" {
        while fraction[count - 1] == b'0' {
            count -= 1;
        }
    }
    append(output, &mut used, &fraction[..count]);
    append(output, &mut used, b"p");
    let exponent = if exponent == 0 {
        -14
    } else {
        i32::from(exponent) - EXPONENT_BIAS
    };
    if exponent < 0 {
        append(output, &mut used, b"-");
    }
    let magnitude = exponent.unsigned_abs() as u8;
    if magnitude >= 10 {
        append(output, &mut used, &[b'0' + magnitude / 10]);
    }
    append(output, &mut used, &[b'0' + magnitude % 10]);
    used
}
/// Original owned hexadecimal text. Allocation failure is a typed fact for
/// the actual API owner to turn into OutOfMemoryError; it never aborts here.
pub fn to_hex_string(h: u16) -> Result<String, std::collections::TryReserveError> {
    let mut storage = [0; 16];
    let length = format_hex(h, &mut storage);
    let mut text = String::new();
    text.try_reserve_exact(length)?;
    for byte in &storage[..length] {
        text.push(char::from(*byte));
    }
    Ok(text)
}
