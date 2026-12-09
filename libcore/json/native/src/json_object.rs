// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original JSONObject selected get/coercion and insertion-order replacement rules.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

use super::{Value, ValueRef, json_exception::{Error, Result}, json_tokener::Tokener, mismatch, units,
    equals_ignore_case, parse_double};
pub(in crate::native_json) fn from_text(input: Option<&[u16]>) -> Result<ValueRef> {
    let actual = Tokener::new(input).next_value()?;
    if matches!(&*actual, Value::Object(_)) { Ok(actual) }
    else { Err(mismatch(&actual, None, "JSONObject")) }
}
fn get(value: &Value, name: Option<&[u16]>) -> Result<ValueRef> {
    let Value::Object(values) = value else { unreachable!("original object receiver") };
    if let Some(name) = name {
        if let Some((_, value)) = values.borrow().iter().find(|(key, _)| key == name) {
            return Ok(value.clone());
        }
    }
    let mut message = units("No value for ");
    message.extend_from_slice(name.unwrap_or(&[110, 117, 108, 108]));
    Err(Error::json(message))
}
pub(in crate::native_json) fn put(value: &Value, name: Vec<u16>, child: ValueRef) -> Result<()> {
    if let Value::Double(number) = &*child {
        if !number.is_finite() {
            return Err(Error::json(units(&format!("Forbidden numeric value: {}",
                native_float_client::to_string_double(*number)))));
        }
    }
    let Value::Object(values) = value else { unreachable!("original object receiver") };
    let mut values = values.borrow_mut();
    if let Some((_, value)) = values.iter_mut().find(|(key, _)| *key == name) { *value = child; }
    else { values.push((name, child)); }
    Ok(())
}
pub(in crate::native_json) fn get_string(value: &Value, name: Option<&[u16]>) -> Result<Option<Vec<u16>>> {
    let actual = get(value, name)?;
    actual.text()?.map(Some).ok_or_else(|| mismatch(&actual, name, "String"))
}
pub(in crate::native_json) fn get_boolean(value: &Value, name: Option<&[u16]>) -> Result<bool> {
    let actual = get(value, name)?;
    match &*actual {
        Value::Boolean(value) => Ok(*value),
        Value::String(value) if equals_ignore_case(value, "true") => Ok(true),
        Value::String(value) if equals_ignore_case(value, "false") => Ok(false),
        _ => Err(mismatch(&actual, name, "boolean")),
    }
}
pub(in crate::native_json) fn get_int(value: &Value, name: Option<&[u16]>) -> Result<i32> {
    let actual = get(value, name)?;
    match &*actual {
        Value::Integer(value) => Ok(*value), Value::Long(value) => Ok(*value as i32),
        Value::Double(value) => Ok(*value as i32),
        Value::String(value) => parse_double(value).map(|value| value as i32)
            .ok_or_else(|| mismatch(&actual, name, "int")),
        _ => Err(mismatch(&actual, name, "int")),
    }
}
pub(in crate::native_json) fn get_array(value: &Value, name: Option<&[u16]>) -> Result<ValueRef> {
    let actual = get(value, name)?;
    if matches!(&*actual, Value::Array(_)) { Ok(actual) }
    else { Err(mismatch(&actual, name, "JSONArray")) }
}
