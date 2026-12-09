// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/TemporaryBuffer.java
// Copyright (C) 2007 The Android Open Source Project

//! Original android.graphics.TemporaryBuffer class state, separate from TextUtils.sTemp.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_temporary_buffer;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Same bounded original mutable char[] allocation, not a snapshot or new Android owner.
pub type CharacterArray = Arc<Mutex<Box<[u16]>>>;
static TEMPORARY: Mutex<Option<CharacterArray>> = Mutex::new(None);

/// Original take-and-clear before allocation. A cached array is reused even for
/// a negative requested length; only a real new-array operation throws then.
pub fn obtain(length: i32) -> Result<CharacterArray, CallbackFailure> {
    let old = TEMPORARY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some(old) = old {
        if old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i64 >= i64::from(length) {
            return Ok(old);
        }
    }
    if length < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec())));
    }
    let mut array = Vec::new();
    array.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    array.resize(length as usize, 0);
    Ok(Arc::new(Mutex::new(array.into_boxed_slice())))
}

/// Original 1000-unit cutoff and same-array publication. Caller chooses the
/// original normal-only or finally recycle point; retained GetChars aliases live.
pub fn recycle(array: CharacterArray) {
    if array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() > 1000 { return; }
    let retired = TEMPORARY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(array);
    drop(retired);
}
