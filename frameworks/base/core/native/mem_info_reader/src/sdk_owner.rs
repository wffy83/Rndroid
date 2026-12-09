// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/util/MemInfoReader.java
// Copyright (C) 2011 The Android Open Source Project

//! API projection to this same Framework MemInfoReader, not APP-side memory parsing/cache.
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};
use super::MemInfoReader as Reader;
// API: C:com.android.internal.util.MemInfoReader#<init>()
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<Reader>()); }
// API: C:com.android.internal.util.MemInfoReader#<init>()
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<Reader>())); }
/// Original constructor's zero-filled Debug.MEMINFO_COUNT long array.
/// # Safety
/// output is uninitialized storage for the returned same-object capability.
// API: C:com.android.internal.util.MemInfoReader#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_mem_info_reader_sdk_new(output: *mut Reference) -> *mut c_void {
    output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(Reader::default())).cast(),
        retain, release ) });
    std::ptr::null_mut()
}
/// Original readMemInfo and finally on the actual same reader.
/// # Safety
/// owner is a live constructor-issued MemInfoReader.
// API: M:com.android.internal.util.MemInfoReader#readMemInfo()
#[no_mangle]
pub unsafe extern "C" fn native_mem_info_reader_sdk_read(owner: *const c_void) -> *mut c_void {
    match (*owner.cast::<Reader>()).read_mem_info() {
        Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle(),
    }
}
/// Original getTotalSize, including Java signed-long multiplication.
/// # Safety
/// owner is the same live reader.
// API: M:com.android.internal.util.MemInfoReader#getTotalSize()
#[no_mangle]
pub unsafe extern "C" fn native_mem_info_reader_sdk_total(owner: *const c_void) -> i64 {
    (*owner.cast::<Reader>()).total_size()
}
