// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ProtoOutputStream.java's four write overloads needed by KeyValueListParser.
//! Java overload policy is expressed here; storage/encoding/compaction stays in
//! the original shared C++ owner. The existing low-level Native APIs are distinct.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_proto_output_java;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;

use native_core_oj::{native_handler_runtime::CallbackFailure, native_throwable_sdk};
use crate::native_proto_output::{Error, Output};
use std::ffi::c_void;

const TYPE_MASK: u64 = 0xff << 32;
const COUNT_MASK: u64 = 0x0f << 40;

/// Same original Java failure, or an actual rejection from the C++ encoder.
/// A C++ false result is never guessed to mean IllegalArgumentException.
#[derive(Debug)]
pub enum WriteError {
    /// The original overload's argument/compaction/encoding Throwable.
    Original(CallbackFailure),
    /// The existing Native encoder's actual failed completion.
    Native(Error),
}
impl From<CallbackFailure> for WriteError {
    fn from(original: CallbackFailure) -> Self {
        Self::Original(original)
    }
}
impl From<Error> for WriteError {
    fn from(error: Error) -> Self { Self::Native(error) }
}
impl std::fmt::Display for WriteError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => error.fmt(out),
            Self::Native(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::Original(error) => error,
            Self::Native(error) => error,
        })
    }
}
extern "C" {
    fn native_proto_output_is_compacted(raw: *mut c_void) -> bool;
    fn native_proto_output_write_i64(raw: *mut c_void, field: u64, value: i64) -> bool;
    fn native_proto_output_write_f32(raw: *mut c_void, field: u64, value: f32) -> bool;
    fn native_proto_output_write_f64(raw: *mut c_void, field: u64, value: f64) -> bool;
    fn native_proto_output_write_utf8(
        raw: *mut c_void,
        field: u64,
        bytes: *const u8,
        length: usize,
    ) -> bool;
}
fn original_argument(message: &str) -> WriteError {
    native_throwable_sdk::illegal_argument_message(Some(
        &message.encode_utf16().collect::<Vec<_>>(),
    ))
    .into()
}
fn accepted(value: bool) -> Result<(), WriteError> {
    if value {
        Ok(())
    } else {
        Err(WriteError::Native(Error::Encoding))
    }
}
fn field_text(field: u64) -> String {
    // ProtoStream.getFieldIdString/getFieldCountString/getFieldTypeString.
    const NAMES: [&str; 18] = [
        "Double", "Float", "Int64", "UInt64", "Int32", "Fixed64", "Fixed32", "Bool", "String",
        "Group", "Message", "Bytes", "UInt32", "Enum", "SFixed32", "SFixed64", "SInt32", "SInt64",
    ];
    let count = field & COUNT_MASK;
    let count = match count >> 40 {
        1 => String::new(),
        2 => "Repeated ".into(),
        5 => "Packed ".into(),
        _ => format!("fieldCount={count} "),
    };
    let kind = field & TYPE_MASK;
    let kind = NAMES
        .get(((kind >> 32) as usize).wrapping_sub(1))
        .map_or_else(|| format!("fieldType={kind}"), |name| (*name).into());
    format!("{count}{kind} tag={} fieldId=0x{field:x}", field as i32)
}
struct Field {
    raw: u64,
    kind: u8,
    repeated: bool,
}
enum Number {
    Integer(i64),
    Float(f32),
}
impl Number {
    fn int(&self) -> i32 {
        match *self {
            Self::Integer(v) => v as i32,
            Self::Float(v) => v as i32,
        }
    }
    fn long(&self) -> i64 {
        match *self {
            Self::Integer(v) => v,
            Self::Float(v) => v as i64,
        }
    }
    fn float(&self) -> f32 {
        match *self {
            Self::Integer(v) => v as f32,
            Self::Float(v) => v,
        }
    }
    fn double(&self) -> f64 {
        match *self {
            Self::Integer(v) => v as f64,
            Self::Float(v) => v as f64,
        }
    }
    fn boolean(&self) -> bool {
        match *self {
            Self::Integer(v) => v != 0,
            Self::Float(v) => v != 0.0,
        }
    }
}
fn java_field(
    output: &mut Output,
    field: i64,
    argument: &str,
    string: bool,
) -> Result<Field, WriteError> {
    // Original assertNotCompacted precedes tag checks and any String encoding.
    if unsafe { native_proto_output_is_compacted(output.native_backend()) } {
        return Err(original_argument("write called after compact"));
    }
    let raw = field as u64;
    let kind = ((raw & TYPE_MASK) >> 32) as u8;
    let count = (raw & COUNT_MASK) >> 40;
    let valid_type = if string {
        kind == 9
    } else {
        matches!(kind, 1..=8 | 13..=18)
    };
    if !matches!(count, 1 | 2 | 5) || !valid_type {
        return Err(original_argument(&format!(
            "Attempt to call write(long, {argument}) with {}",
            field_text(raw)
        )));
    }
    Ok(Field {
        raw,
        kind,
        repeated: count != 1,
    })
}
fn java_number(
    output: &mut Output,
    field: i64,
    number: Number,
    argument: &str,
) -> Result<(), WriteError> {
    let field = java_field(output, field, argument, false)?;
    let pointer = unsafe { output.native_backend() };
    match field.kind {
        1 => {
            let value = number.double();
            if !field.repeated && value == 0.0 {
                return Ok(());
            }
            let value = if value.is_nan() {
                f64::from_bits(0x7ff8000000000000)
            } else {
                value
            };
            accepted(unsafe { native_proto_output_write_f64(pointer, field.raw, value) })
        }
        2 => {
            let value = number.float();
            if !field.repeated && value == 0.0 {
                return Ok(());
            }
            let value = if value.is_nan() {
                f32::from_bits(0x7fc00000)
            } else {
                value
            };
            accepted(unsafe { native_proto_output_write_f32(pointer, field.raw, value) })
        }
        _ => {
            let value = match field.kind {
                5 | 7 | 13 | 14 | 15 | 17 => i64::from(number.int()),
                8 => i64::from(number.boolean()),
                _ => number.long(),
            };
            if !field.repeated && value == 0 {
                return Ok(());
            }
            // C++ int32/enum use five-byte negatives. Java's two signed
            // overloads use sign-extended ten-byte varints; the same C++
            // int64 primitive emits those exact bytes with the same tag.
            let raw = if matches!(field.kind, 5 | 14) {
                (field.raw & !TYPE_MASK) | (3_u64 << 32)
            } else {
                field.raw
            };
            accepted(unsafe { native_proto_output_write_i64(pointer, raw, value) })
        }
    }
}
/// Original write(long fieldId, int): full count/type validation and Java conversions.
pub fn write_int(output: &mut Output, field: i64, value: i32) -> Result<(), WriteError> {
    java_number(output, field, Number::Integer(i64::from(value)), "int")
}
/// Original write(long fieldId, long), without reducing fieldId to its low tag bits.
pub fn write_long(output: &mut Output, field: i64, value: i64) -> Result<(), WriteError> {
    java_number(output, field, Number::Integer(value), "long")
}
/// Original write(long fieldId, float), including Java saturating casts and NaN bits.
pub fn write_float(output: &mut Output, field: i64, value: f32) -> Result<(), WriteError> {
    java_number(output, field, Number::Float(value), "float")
}
/// Original start(long)/writes/end on the same existing encoder. The complete
/// type/count fieldId is checked before begin; the internal Rust call uses a
/// balanced lexical operation rather than exposing Java token representation.
/// Write failure retains the same unfinished object and partial prefix.
pub fn message(output: &mut Output, field: i64,
    write: impl FnOnce(&mut Output) -> Result<(), WriteError>) -> Result<(), WriteError> {
    if unsafe { native_proto_output_is_compacted(output.native_backend()) } {
        return Err(original_argument("write called after compact"));
    }
    let raw = field as u64;
    let count = (raw & COUNT_MASK) >> 40;
    if raw & TYPE_MASK != 11 << 32 || !matches!(count, 1 | 2 | 5) {
        return Err(original_argument(&format!("Attempt to call start(long) with {}", field_text(raw))));
    }
    output.object(raw as u32, count != 1, write)
}
/// Original nullable write(long fieldId, String), with validation before UTF-8 conversion.
pub fn write_string(
    output: &mut Output,
    field: i64,
    value: Option<&[u16]>,
) -> Result<(), WriteError> {
    let field = java_field(output, field, "String", true)?;
    let value = value.unwrap_or(&[]);
    if value.is_empty() {
        if !field.repeated {
            return Ok(());
        }
        // Original writeRepeatedStringImpl emits the empty item without
        // invoking String.getBytes on either null or the empty String.
        return accepted(unsafe {
            native_proto_output_write_utf8(
                output.native_backend(),
                field.raw,
                value.as_ptr().cast(),
                0,
            )
        });
    }
    // This original call has the fixed, mandatory "UTF-8" literal. Native
    // uses the same Core String/CoreLibart UTF-8 value facet directly; no
    // Charset object escapes, and Java's private name-cache/provider mechanism
    // is not introduced into this fixed byte-output operation. Dynamic name
    // selection remains the separate Core Charset owner's responsibility.
    let bytes = native_core_oj::native_java_lang_string::get_bytes_utf8(value)?;
    accepted(unsafe {
        native_proto_output_write_utf8(
            output.native_backend(),
            field.raw,
            bytes.as_ptr(),
            bytes.len(),
        )
    })
}
