// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached value coercion in Android 14's shared XmlUtils.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_xml_utils_value;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

/// XmlUtils.convertValueToList for its actual String consumers. Empty/null values
/// return before options.length; null entries never equal a nonempty String.
pub fn convert_value_to_list(value: Option<&[u16]>, options: Option<&[Option<&[u16]>]>,
    default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(default); };
    let options = options.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(options.iter().position(|option| *option == Some(value)).map_or(default, |index| index as i32))
}

/// Only 1/true/TRUE are true; every other nonempty value is false.
pub fn convert_value_to_boolean(value: Option<&[u16]>, default: bool) -> bool {
    let Some(value) = value.filter(|value| !value.is_empty()) else { return default; };
    value == [49] || value == [116, 114, 117, 101] || value == [84, 82, 85, 69]
}

/// XmlUtils.convertValueToUnsignedInt and parseUnsignedIntAttribute. Despite its
/// name the original parses a *signed long* then truncates to int, accepting
/// decimal negative values and requiring Long's overflow/digit behavior.
#[cfg(target_os="android")]
pub fn convert_value_to_unsigned_int(value: Option<&[u16]>, default: i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(default); };
    let mut index = 0;
    let mut radix = 10;
    if value[0] == 48 {
        if value.len() == 1 { return Ok(0); }
        if value[1] == 120 || value[1] == 88 { index = 2; radix = 16; }
        else { index = 1; radix = 8; }
    } else if value[0] == 35 { index = 1; radix = 16; }
    native_core_oj::native_long_sdk_owner::parse_long_radix(Some(&value[index..]), radix)
        .map(|bits| bits as i32)
}
enum IntegerConversionFailure {
    StringIndex { length: usize, index: usize },
    NumberFormat { input: Vec<u16>, radix: i32 },
}

fn convert_int_units(text: Option<&[u16]>, default_value: i32)
    -> Result<i32, IntegerConversionFailure> {
    let text = match text { Some(text) if !text.is_empty() => text, _ => return Ok(default_value) };
    let mut sign = 1_i32;
    let mut index = 0;
    let mut radix = 10;
    if text[0] == u16::from(b'-') { sign = -1; index += 1; }
    // Original XmlUtils dereferences nm.charAt(index) before Integer.parseInt. In
    // particular "-" is a String bounds failure, not a NumberFormatException.
    let first = *text.get(index).ok_or(IntegerConversionFailure::StringIndex {
        length: text.len(), index })?;
    if first == u16::from(b'0') {
        if index == text.len() - 1 { return Ok(0); }
        let next = text[index + 1];
        if next == u16::from(b'x') || next == u16::from(b'X') { index += 2; radix = 16; }
        else { index += 1; radix = 8; }
    } else if first == u16::from(b'#') { index += 1; radix = 16; }
    let digits = &text[index..];
    native_decimal_parse::i32_radix_from_utf16(digits, radix)
        .map(|value| value.wrapping_mul(sign))
        .ok_or_else(|| IntegerConversionFailure::NumberFormat { input: digits.to_vec(), radix })
}

/// Original XmlUtils.convertValueToInt with the actual UTF-16 Integer digit/overflow
/// rules and producer-owned exceptions. Empty/null text defaults before any charAt.
/// The same immutable input remains borrowed until the original parse completes.
pub fn convert_value_to_int_classified(text: Option<&[u16]>, default_value: i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    convert_int_units(text, default_value).map_err(|failure| match failure {
        IntegerConversionFailure::StringIndex { length, index } => {
            let message = format!("length={length}; index={index}").to_utf16_vec();
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&message))
        }
        IntegerConversionFailure::NumberFormat { input, radix } => {
            // Integer.forInputString preserves the original substring, not the full
            // prefixed XmlUtils argument, and omits the radix suffix only for decimal.
            let mut message = "For input string: \"".to_utf16_vec();
            message.extend(input);
            message.push(u16::from(b'"'));
            if radix != 10 { message.extend(format!(" under radix {radix}").encode_utf16()); }
            native_throwable_sdk::number_format_message(Some(&message))
        }
    })
}

/// Existing unthemed TypedArray client still consumes its old String error boundary.
/// It uses the same original parser, not another ASCII algorithm or stateful adapter.
/// That client's loss of the original exception remains an explicit old limitation.
pub fn convert_value_to_int(text: &str, default_value: i32) -> Result<i32, String> {
    convert_int_units(Some(&text.to_utf16_vec()), default_value)
        .map_err(|_| format!("XmlUtils.convertValueToInt invalid integer {text:?}"))
}
