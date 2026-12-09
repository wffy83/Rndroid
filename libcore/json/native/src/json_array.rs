// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! JSONArray's original first-value construction and non-null get.
use super::{Value, ValueRef, json_exception::{Error, Result}, json_tokener::Tokener, mismatch, units};
pub(in crate::native_json) fn from_text(input: Option<&[u16]>) -> Result<ValueRef> {
    let value = Tokener::new(input).next_value()?;
    if matches!(&*value, Value::Array(_)) { Ok(value) }
    else { Err(mismatch(&value, None, "JSONArray")) }
}
pub(in crate::native_json) fn get(value: &Value, index: i32) -> Result<ValueRef> {
    let Value::Array(values) = value else { unreachable!("original array receiver") };
    let values = values.borrow();
    let value = usize::try_from(index).ok().and_then(|index| values.get(index)).cloned()
        .ok_or_else(|| Error::index(index, values.len()))?;
    if matches!(&*value, Value::JavaNull) {
        Err(Error::json(units(&format!("Value at {index} is null."))))
    } else { Ok(value) }
}
