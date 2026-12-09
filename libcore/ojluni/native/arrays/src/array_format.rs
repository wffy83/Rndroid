// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Arrays.java's nine shallow toString overloads. The callback belongs to the
//! real Object[] owner and reads/String.valueOf's one current element at a time.
use native_handler_runtime::CallbackFailure;
use crate::native_string_builder::{Error, StringBuilder};
use std::sync::Arc;

const NULL: &[u16] = &[110, 117, 108, 108];
const EMPTY: &[u16] = &[91, 93];
pub(super) fn failure(error: Error) -> CallbackFailure {
    use native_throwable_sdk as throwable;
    match error {
        Error::Allocation(message) => throwable::out_of_memory_message(
            message.as_ref().map(|text| text.encode_utf16().collect::<Vec<_>>()).as_deref()),
        Error::StringBounds(message) => throwable::string_index_out_of_bounds_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        Error::Bounds(message) => throwable::index_out_of_bounds_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        Error::NegativeSize(length) => throwable::negative_array_size_message(
            Some(&length.to_string().encode_utf16().collect::<Vec<_>>())),
        Error::ArrayBounds { length, index } => throwable::array_index_out_of_bounds_message(
            Some(&format!("length={length}; index={index}").encode_utf16().collect::<Vec<_>>())),
    }
}

// One delimiter/evaluation order for checked StringBuilder output and the
// existing infallible byte text consumer. No array snapshot or retained callback.
fn write_layout<E>(length: Option<usize>, write: &mut dyn FnMut(&[u16]) -> Result<(), E>,
    mut element: impl FnMut(usize, &mut dyn FnMut(&[u16]) -> Result<(), E>) -> Result<(), E>)
    -> Result<(), E> {
    let Some(length) = length else { return write(NULL); };
    if length == 0 { return write(EMPTY); }
    write(&[91])?;
    for index in 0..length {
        element(index, write)?;
        if index == length - 1 { return write(&[93]); }
        write(&[44, 32])?;
    }
    unreachable!("nonempty original array returns at its last element")
}
pub(super) fn format_array(length: Option<usize>,
    element: impl FnMut(usize, &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    if length.is_none() { return Ok(Arc::new(NULL.to_vec())); }
    if length == Some(0) { return Ok(Arc::new(EMPTY.to_vec())); }
    let builder = StringBuilder::new().map_err(failure)?;
    write_layout(length, &mut |text| builder.append_utf16(Some(text)).map_err(failure), element)?;
    builder.string_value().map_err(failure)
}
fn primitive<T>(values: Option<&[T]>,
    mut element: impl FnMut(&T, &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let length = values.map(<[T]>::len);
    let values = values.unwrap_or(&[]);
    format_array(length, |index, write| element(&values[index], write))
}
fn integer<E>(value: i64, write: &mut dyn FnMut(&[u16]) -> Result<(), E>) -> Result<(), E> {
    // Long.MIN_VALUE needs 19 digits and its sign. No temporary numeric String.
    let mut text = [0u16; 20];
    let mut start = text.len();
    let mut magnitude = value.unsigned_abs();
    loop {
        start -= 1; text[start] = 48 + (magnitude % 10) as u16;
        magnitude /= 10;
        if magnitude == 0 { break; }
    }
    if value < 0 { start -= 1; text[start] = 45; }
    write(&text[start..])
}
fn byte<E>(value: u8, write: &mut dyn FnMut(&[u16]) -> Result<(), E>) -> Result<(), E> {
    integer(i64::from(value as i8), write)
}
pub(super) fn write_bytes<E>(values: Option<&[u8]>, write: &mut dyn FnMut(&[u16]) -> Result<(), E>)
    -> Result<(), E> {
    let length = values.map(<[u8]>::len);
    let values = values.unwrap_or(&[]);
    write_layout(length, write, |index, write| byte(values[index], write))
}
fn decimal(text: &str, write: &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    // Canonical Float/Double output is ASCII and at most 24 units (including
    // sign, 17 significant digits, decimal point and exponent). Keep a stack span.
    let mut units = [0u16; 24];
    for (unit, byte) in units.iter_mut().zip(text.bytes()) { *unit = u16::from(byte); }
    write(&units[..text.len()])
}

/// Original Arrays.toString(boolean[]), including null and an empty array.
pub fn boolean_array_to_string(values: Option<&[bool]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| write(if *value { &[116, 114, 117, 101] } else { &[102, 97, 108, 115, 101] }))
}
/// Original signed Arrays.toString(byte[]); input bytes retain their original bits.
pub fn byte_array_to_string(values: Option<&[u8]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| byte(*value, write))
}
/// Original Arrays.toString(char[]), preserving every UTF-16 unit without quotes.
pub fn char_array_to_string(values: Option<&[u16]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| write(std::slice::from_ref(value)))
}
/// Original Arrays.toString(short[]), using decimal signed values.
pub fn short_array_to_string(values: Option<&[i16]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| integer(i64::from(*value), write))
}
/// Original Arrays.toString(int[]), including the minimum signed value.
pub fn int_array_to_string(values: Option<&[i32]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let length = values.map(<[i32]>::len);
    let values = values.unwrap_or(&[]);
    int_array_to_string_live(length, |index| Ok(values[index]))
}
/// Original int[] rendering over the actual fixed array's current elements.
/// read performs one original array access at its print position; its owner must
/// end any storage guard before returning or propagating the same failure.
/// The array stays retained by the caller/closure through the complete RETURN;
/// no snapshot, retained callback, or array lock crosses formatting/error code.
pub fn int_array_to_string_live(length: Option<usize>,
    mut read: impl FnMut(usize) -> Result<i32, CallbackFailure>)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    format_array(length, |index, write| integer(i64::from(read(index)?), write))
}
/// Original Arrays.toString(long[]), including the minimum signed value.
pub fn long_array_to_string(values: Option<&[i64]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| integer(*value, write))
}
/// Original Arrays.toString(float[]), using the shared FloatingDecimal formatter.
pub fn float_array_to_string(values: Option<&[f32]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| decimal(&crate::native_floating_decimal::float_to_string(value.to_bits()), write))
}
/// Original Arrays.toString(double[]), using the shared FloatingDecimal formatter.
pub fn double_array_to_string(values: Option<&[f64]>) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    primitive(values, |value, write| decimal(&crate::native_floating_decimal::double_to_string(value.to_bits()), write))
}
/// Original shallow Arrays.toString(Object[]). None is a null array. The real
/// owner supplies its fixed length, then reads each actual current element and
/// calls its virtual String.valueOf/toString only at that index. A null element
/// or null override result appends "null"; failures keep the same CallbackFailure.
/// No builder lock spans read, no later element is prefetched, and nested arrays
/// retain their own Object.toString rather than being recursively expanded.
pub fn object_array_to_string(length: Option<usize>,
    mut read: impl FnMut(usize) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    format_array(length, |index, write| {
        let value = read(index)?;
        write(value.as_deref().map(Vec::as_slice).unwrap_or(NULL))
    })
}
