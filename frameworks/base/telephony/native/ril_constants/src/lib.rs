// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/telephony/java/com/android/internal/telephony/RILConstants.java
// Copyright (C) 2006 The Android Open Source Project

//! The reached RILConstants.PREFERRED_NETWORK_MODE field, not a radio service implementation.
#[cfg(native_framework_libcore)]
use crate::native_telephony_properties;
use std::ffi::c_void;
use std::sync::Mutex;

// Original field captures the first optional list element once. Null/empty select WCDMA_PREF.
// Stored in one shared process image, never copied into Settings or Telephony client statics.
static PREFERRED_NETWORK_MODE: Mutex<Option<Result<i32, String>>> = Mutex::new(None);
const NETWORK_MODE_WCDMA_PREF: i32 = 0;

/// Returns the original shared field. Error bytes are borrowed during the synchronous callback.
/// # Safety
/// output must be writable, and receive/context must be a live synchronous error sink.
#[no_mangle]
pub unsafe extern "C" fn native_ril_preferred_network_mode(output: *mut i32,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void) -> bool {
    let value = PREFERRED_NETWORK_MODE.lock()
        .map_err(|_| "RIL default field lock poisoned".to_owned())
        .and_then(|mut value| value.get_or_insert_with(|| {
            native_telephony_properties::default_network()
                .map(|list| list.first().copied().flatten().unwrap_or(NETWORK_MODE_WCDMA_PREF))
        }).clone());
    match value {
        Ok(value) if !output.is_null() => { *output = value; true }
        value => {
            let error = value.err().unwrap_or_else(|| "RIL default output is null".to_owned());
            receive(context, error.as_ptr(), error.len());
            false
        }
    }
}
