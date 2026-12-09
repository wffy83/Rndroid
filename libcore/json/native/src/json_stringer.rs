// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original compact JSONStringer value/key order and UTF-16 quoting.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

use super::{Value, json_exception::{Error, Result}, units};
fn string(text: &[u16], output: &mut Vec<u16>) {
    output.push(34);
    for unit in text {
        match unit {
            34 | 92 | 47 => { output.push(92); output.push(*unit); }
            9 => output.extend_from_slice(&[92, 116]), 8 => output.extend_from_slice(&[92, 98]),
            10 => output.extend_from_slice(&[92, 110]), 13 => output.extend_from_slice(&[92, 114]),
            12 => output.extend_from_slice(&[92, 102]),
            0..=31 => {
                output.extend_from_slice(&[92, 117]);
                for shift in [12, 8, 4, 0] {
                    let digit = (unit >> shift) & 15;
                    output.push(if digit < 10 { 48 + digit } else { 97 + digit - 10 });
                }
            }
            _ => output.push(*unit),
        }
    }
    output.push(34);
}
fn number(value: &Value) -> Result<Vec<u16>> {
    match value {
        Value::Integer(number) => Ok(units(&number.to_string())),
        Value::Long(number) => Ok(units(&number.to_string())),
        Value::Double(number) => {
            if !number.is_finite() {
                return Err(Error::json(units(&format!("Forbidden numeric value: {}",
                    native_float_client::to_string_double(*number)))));
            }
            if *number == 0.0 && number.is_sign_negative() { return Ok(units("-0")); }
            let integer = *number as i64;
            if *number == integer as f64 { Ok(units(&integer.to_string())) }
            else { Ok(units(&native_float_client::to_string_double(*number))) }
        }
        _ => unreachable!("original Number receiver"),
    }
}
fn write(value: &Value, output: &mut Vec<u16>) -> Result<()> {
    match value {
        Value::Array(values) => {
            output.push(91);
            for (index, child) in values.borrow().iter().enumerate() {
                if index != 0 { output.push(44); } write(child, output)?;
            }
            output.push(93);
        }
        Value::Object(values) => {
            output.push(123);
            for (index, (key, child)) in values.borrow().iter().enumerate() {
                if index != 0 { output.push(44); } string(key, output); output.push(58); write(child, output)?;
            }
            output.push(125);
        }
        Value::String(text) => string(text, output),
        Value::JavaNull | Value::Null => output.extend(units("null")),
        Value::Boolean(value) => output.extend(units(if *value { "true" } else { "false" })),
        Value::Integer(_) | Value::Long(_) | Value::Double(_) => output.extend(number(value)?),
    }
    Ok(())
}
pub(in crate::native_json) fn to_string(value: &Value) -> Result<Option<Vec<u16>>> {
    let mut output = Vec::new();
    match write(value, &mut output) {
        Ok(()) => Ok(Some(output)), Err(error) if error.is_json => Ok(None), Err(error) => Err(error),
    }
}
