// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native immutable UTF-16 values. Sharing retains data, not a Java object or identity slot.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use std::{ffi::c_void, sync::Arc};

/// The actual immutable text shared by native producers and their aliases.
pub type SharedUtf16 = Arc<Vec<u16>>;

/// Copies an already validated substring; the full value retains its same data.
/// # Safety
/// `begin <= end <= value.len()` and the original length fits in i32.
pub unsafe fn substring_valid(value: &SharedUtf16, begin: usize, end: usize)
    -> Result<SharedUtf16, CallbackFailure> {
    if begin == 0 && end == value.len() { return Ok(value.clone()); }
    let mut output = Vec::new();
    output.try_reserve_exact(end - begin)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.extend_from_slice(&value[begin..end]);
    Ok(Arc::new(output))
}

/// Original UTF-16 trim rule: only units at or below U+0020 are removed.
pub fn trim(value: &SharedUtf16) -> Result<SharedUtf16, CallbackFailure> {
    let mut begin = 0;
    let mut end = value.len();
    while begin < end && value[begin] <= 32 { begin += 1; }
    while begin < end && value[end - 1] <= 32 { end -= 1; }
    // The two loops prove the primitive range; no callback runs under a data loan.
    unsafe { substring_valid(value, begin, end) }
}

/// Transfers one immutable value into its typed native API data view.
pub fn into_sdk(value: SharedUtf16) -> Utf16String {
    let data = value.as_ptr();
    let length = value.len();
    let owner = unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) };
    // This exact immutable Arc<Vec<u16>> owns the stable span. Its callbacks
    // only retain/release that same native data and are valid on every thread.
    unsafe { Utf16String::from_owned_parts(owner, data, length) }
}

// API: C:java.lang.String#<init>(char[])
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<Vec<u16>>());
}
// API: C:java.lang.String#<init>(char[])
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<Vec<u16>>()));
}
