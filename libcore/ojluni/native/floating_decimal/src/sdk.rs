// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical stateless Float/Double SDK; all numeric algorithms remain in Framework's libcore owner.
extern "C" {
    fn native_float_sdk_to_string(bits: u32, output: *mut u8, capacity: usize) -> isize;
    fn native_double_sdk_to_string(bits: u64, output: *mut u8, capacity: usize) -> isize;
    fn native_float_sdk_parse(input: *const u8, length: usize, bits: *mut u32) -> i32;
    fn native_double_sdk_parse(input: *const u8, length: usize, bits: *mut u64) -> i32;
}

/// NumberFormatException message retained at the caller's catch boundary.
#[derive(Debug)]
pub struct NumberFormat(pub String);
impl std::fmt::Display for NumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for NumberFormat {}
/// Float.parseFloat without sharing a Rust allocator or parser implementation with consumers.
pub fn parse(input: &str) -> Result<f32, NumberFormat> {
    let mut bits = 0;
    match unsafe { native_float_sdk_parse(input.as_ptr(), input.len(), &mut bits) } {
        0 => Ok(f32::from_bits(bits)),
        1 => Err(NumberFormat("empty String".to_owned())),
        2 => Err(NumberFormat("multiple points".to_owned())),
        _ => Err(NumberFormat(format!("For input string: \"{}\"", input.trim_matches(|c| c <= '\u{20}')))),
    }
}

/// Double.parseDouble through the same shared FloatingDecimal owner and Java lexical grammar.
pub fn parse_double(input: &str) -> Result<f64, NumberFormat> {
    let mut bits = 0;
    match unsafe { native_double_sdk_parse(input.as_ptr(), input.len(), &mut bits) } {
        0 => Ok(f64::from_bits(bits)),
        1 => Err(NumberFormat("empty String".to_owned())),
        2 => Err(NumberFormat("multiple points".to_owned())),
        _ => Err(NumberFormat(format!("For input string: \"{}\"", input.trim_matches(|c| c <= '\u{20}')))),
    }
}

/// API-34 Float.toString, including signed zero and Java exponent/rounding conventions.
pub fn to_string(value: f32) -> String {
    let mut bytes = [0_u8; 32];
    let size = unsafe { native_float_sdk_to_string(value.to_bits(), bytes.as_mut_ptr(), bytes.len()) };
    assert!(size > 0 && size as usize <= bytes.len(), "invalid Float formatting ABI result");
    String::from_utf8(bytes[..size as usize].to_vec()).expect("Float output is ASCII")
}

/// API-34 Double.toString using the same producer's digits(53)/getChars algorithm.
pub fn to_string_double(value: f64) -> String {
    let mut bytes = [0_u8; 32];
    let size = unsafe { native_double_sdk_to_string(value.to_bits(), bytes.as_mut_ptr(), bytes.len()) };
    assert!(size > 0 && size as usize <= bytes.len(), "invalid Double formatting ABI result");
    String::from_utf8(bytes[..size as usize].to_vec()).expect("Double output is ASCII")
}
