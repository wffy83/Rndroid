// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/HexDump.java
//   Copyright (C) 2006 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/HexDump.java.
//! Pure original-owner operations: no retained references, static mutable state or GC edges.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_hex_dump;

use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
/// Canonical Core StringBuilder; the public append helper keeps its same object.
pub use native_core_oj::native_string_builder::StringBuilder;
use native_core_oj::native_string_builder::Error as BuilderError;
use std::sync::Arc;
const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";
const HEX_LOWER_CASE_DIGITS: &[u8; 16] = b"0123456789abcdef";
/// Original public implicit constructor; this stateless class holds no references.
#[derive(Default)]
pub struct HexDump;
impl HexDump {
    /// Original constructor.
    pub fn new() -> Self {
        Self
    }
}
fn reserve(out: &mut String, additional: usize) -> Result<(), CallbackFailure> {
    out.try_reserve(additional)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
fn append(out: &mut String, value: &str) -> Result<(), CallbackFailure> {
    reserve(out, value.len())?;
    out.push_str(value);
    Ok(())
}
fn push(out: &mut String, value: u8) -> Result<(), CallbackFailure> {
    reserve(out, 1)?;
    out.push(char::from(value));
    Ok(())
}
/// Original appendByteAsHex; returns the same builder and preserves a failed append's prefix.
pub fn append_byte_as_hex(
    builder: Option<&Arc<StringBuilder>>,
    byte: u8,
    upper: bool,
) -> Result<Arc<StringBuilder>, CallbackFailure> {
    let digits = if upper {
        HEX_DIGITS
    } else {
        HEX_LOWER_CASE_DIGITS
    };
    let builder = builder.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to invoke virtual method 'java.lang.StringBuilder java.lang.StringBuilder.append(char)' on a null object reference".to_utf16_vec())))?;
    builder.append_char(u16::from(digits[usize::from(byte >> 4)])).map_err(builder_failure)?;
    builder.append_char(u16::from(digits[usize::from(byte & 15)])).map_err(builder_failure)?;
    Ok(builder.clone())
}
fn builder_failure(error:BuilderError)->CallbackFailure{
    match error{
        BuilderError::Allocation(message)=>native_throwable_sdk::out_of_memory_message(message.as_deref().map(str::to_utf16_vec).as_deref()),
        BuilderError::StringBounds(message)=>native_throwable_sdk::string_index_out_of_bounds_message(Some(&message.to_utf16_vec())),
        BuilderError::Bounds(message)=>native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec())),
        BuilderError::NegativeSize(length)=>native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec())),
        BuilderError::ArrayBounds{length,index}=>bounds(length,index),
    }
}
/// Original byte overload, using a fresh one-byte value array.
pub fn to_byte_array_byte(byte: u8) -> [u8; 1] {
    [byte]
}
/// Original int overload: big-endian two's-complement bytes.
pub fn to_byte_array_int(value: i32) -> [u8; 4] {
    value.to_be_bytes()
}
/// Original byte toHexString.
pub fn to_hex_string_byte(value: u8) -> Result<String, CallbackFailure> {
    to_hex_string(Some(&to_byte_array_byte(value)))
}
/// Original int toHexString, always eight uppercase digits.
pub fn to_hex_string_int(value: i32) -> Result<String, CallbackFailure> {
    to_hex_string(Some(&to_byte_array_int(value)))
}
/// Original toHexString(byte[]), with the length dereference before delegated allocation.
pub fn to_hex_string(array: Option<&[u8]>) -> Result<String, CallbackFailure> {
    to_hex_string_case(array, true)
}
/// Original toHexString(byte[], boolean).
pub fn to_hex_string_case(array: Option<&[u8]>, upper: bool) -> Result<String, CallbackFailure> {
    let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    to_hex_string_range_case(Some(array), 0, array.len() as i32, upper)
}
/// Original toHexString(byte[], offset, length).
pub fn to_hex_string_range(
    array: Option<&[u8]>,
    offset: i32,
    length: i32,
) -> Result<String, CallbackFailure> {
    to_hex_string_range_case(array, offset, length, true)
}
/// Original allocation, signed-int loop bounds, nullable zero-length and bounds failure order.
pub fn to_hex_string_range_case(
    array: Option<&[u8]>,
    offset: i32,
    length: i32,
    upper: bool,
) -> Result<String, CallbackFailure> {
    let size = length.wrapping_mul(2);
    if size < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().to_utf16_vec(),
        )));
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(size as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.resize(size as usize, 0);
    let digits = if upper {
        HEX_DIGITS
    } else {
        HEX_LOWER_CASE_DIGITS
    };
    let mut destination = 0;
    let output_length = output.len();
    for index in offset..offset.wrapping_add(length) {
        let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = array
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(array.len(), index))?;
        // Java evaluates the output-array index before storing each already-read byte nibble.
        for nibble in [value >> 4, value & 15] {
            *output
                .get_mut(destination)
                .ok_or_else(|| bounds(output_length, destination as i32))? =
                digits[usize::from(nibble)];
            destination += 1;
        }
    }
    // All initialized bytes are ASCII (including Java's zero-initialized unfilled chars).
    Ok(unsafe { String::from_utf8_unchecked(output) })
}
/// Original hexStringToByteArray, preserving unpaired UTF-16 and first-nibble error precedence.
pub fn hex_string_to_byte_array(text: Option<&[u16]>) -> Result<Vec<u8>, CallbackFailure> {
    let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(text.len() / 2)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.resize(text.len() / 2, 0);
    for index in (0..text.len()).step_by(2) {
        let high = to_byte(text[index])?;
        let low = *text.get(index + 1).ok_or_else(|| {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(
                &format!("length={}; index={}", text.len(), index + 1).to_utf16_vec(),
            ))
        })?;
        bytes[index / 2] = (high << 4) | to_byte(low)?;
    }
    Ok(bytes)
}
fn to_byte(value: u16) -> Result<u8, CallbackFailure> {
    match value {
        0x30..=0x39 => Ok((value - 0x30) as u8),
        0x41..=0x46 => Ok((value - 0x41 + 10) as u8),
        0x61..=0x66 => Ok((value - 0x61 + 10) as u8),
        _ => {
            let mut message = "Invalid hex char '".to_utf16_vec();
            message.push(value);
            message.push(39);
            Err(native_throwable_sdk::runtime_exception_message(Some(
                &message,
            )))
        }
    }
}
/// Original nullable whole-array dump; the result contains only ASCII characters.
pub fn dump_hex_string(bytes: Option<&[u8]>) -> Result<String, CallbackFailure> {
    dump_hex_string_range(bytes, 0, bytes.map_or(0, |b| b.len() as i32))
}
/// Original dumpHexString(byte[], offset, length), including empty and final full-row rules.
pub fn dump_hex_string_range(
    bytes: Option<&[u8]>,
    offset: i32,
    length: i32,
) -> Result<String, CallbackFailure> {
    let mut output = String::new();
    let Some(bytes) = bytes else {
        append(&mut output, "(null)")?;
        return Ok(output);
    };
    append(&mut output, "\n0x")?;
    append(&mut output, &to_hex_string_int(offset)?)?;
    let mut line = [0u8; 16];
    let mut count = 0;
    for index in offset..offset.wrapping_add(length) {
        if count == 16 {
            push(&mut output, b' ')?;
            append_ascii(&mut output, &line)?;
            append(&mut output, "\n0x")?;
            append(&mut output, &to_hex_string_int(index)?)?;
            count = 0;
        }
        let value = bytes
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(bytes.len(), index))?;
        push(&mut output, b' ')?;
        // The original dump's private ASCII builder writes these two nibbles
        // directly; only appendByteAsHex accepts an external Core builder.
        push(&mut output,HEX_DIGITS[usize::from(value >> 4)])?;
        push(&mut output,HEX_DIGITS[usize::from(value & 15)])?;
        line[count] = value;
        count += 1;
    }
    if count != 16 {
        for _ in 0..(16 - count) * 3 + 1 {
            push(&mut output, b' ')?;
        }
        append_ascii(&mut output, &line[..count])?;
    }
    Ok(output)
}
fn append_ascii(output: &mut String, bytes: &[u8]) -> Result<(), CallbackFailure> {
    for byte in bytes {
        push(
            output,
            if *byte > b' ' && *byte < b'~' {
                *byte
            } else {
                b'.'
            },
        )?;
    }
    Ok(())
}

fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
