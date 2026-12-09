// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseIntArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original default capacity and append path of the same SparseIntArray owner.
use super::*;
impl SparseIntArray {
    /// Original default constructor delegates to capacity zero, not ten.
    pub fn try_new() -> Result<Self, CallbackFailure> {
        Self::with_capacity(0)
    }
}
/// # Safety
/// value is this same canonical object; no callback spans the field loan.
// API: M:android.util.SparseIntArray#append(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_append(
    value: *const native_application_abi::Reference,
    key: i32,
    incoming: i32,
) -> *mut std::ffi::c_void {
    let result = (|| {
        let object = super::object(value)?;
        let result = object
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .append(key, incoming);
        result
    })();
    super::finish(result)
}
