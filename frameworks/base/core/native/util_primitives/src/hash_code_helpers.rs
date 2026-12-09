// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/camera2/utils/HashCodeHelpers.java
// Copyright (C) 2014 The Android Open Source Project

//! Original android.hardware.camera2.utils.HashCodeHelpers.java. The three
//! stateless overloads stay in Framework; this is not another camera authority.
use native_handler_runtime::CallbackFailure;
use crate::native_map_collections::{ObjectArray, TypedArray};
use std::sync::Arc;
/// Original implicit empty constructor and stateless helper class.
#[derive(Default)]
pub struct HashCodeHelpers;
impl HashCodeHelpers {
    /// Original empty implicit public constructor.
    pub const fn new() -> Self {
        Self
    }
}
fn mix(hash: i32, value: i32) -> i32 {
    hash.wrapping_shl(5).wrapping_sub(hash) ^ value
}
/// Original nullable int varargs array, preserving signed wrapping arithmetic.
pub fn hash_code_int(array: Option<&[i32]>) -> i32 {
    array.map_or(0, |array| {
        array.iter().fold(1, |hash, &value| mix(hash, value))
    })
}
/// Original nullable float varargs array, using the actual shared Core Float
/// canonical bit operation (including all NaNs and distinct signed zeros).
pub fn hash_code_float(array: Option<&[f32]>) -> i32 {
    array.map_or(0, |array| {
        array.iter().fold(1, |hash, &value| {
            mix(
                hash,
                crate::native_java_float::float_to_int_bits(value),
            )
        })
    })
}
/// Original nullable object varargs array. Each current nonnull receiver's
/// original hashCode runs in order, outside data loans; null contributes zero.
/// This helper owns no elements, callback, class table or process state.
pub fn hash_code_generic<T: ?Sized>(
    array: Option<&ObjectArray<Arc<T>>>,
    mut hash_code: impl FnMut(&T) -> Result<i32, CallbackFailure>,
) -> Result<i32, CallbackFailure> {
    let Some(array) = array else {
        return Ok(0);
    };
    let length = array.len();
    let mut hash = 1;
    for index in 0..length {
        // This is the same captured original array, read LIVE at each index.
        // get retains just this object and ends its data loan before virtual hash.
        let value = array.get(index)?;
        let value = match value {
            Some(value) => hash_code(&value)?,
            None => 0,
        };
        hash = mix(hash, value);
    }
    Ok(hash)
}
