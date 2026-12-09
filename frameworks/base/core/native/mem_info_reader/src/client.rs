// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/MemInfoReader.java
//   Copyright (C) 2011 The Android Open Source Project

//! MemInfoReader API-only APP reader; counters and Debug implementation remain Framework-owned.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original per-instance reader capability, not an APP process memory cache.
/// - 0 / external loan / same Framework reader and its fixed counters / final SDK holder.
pub struct MemInfoReader(Reference);
impl MemInfoReader {
    /// Original constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_mem_info_reader_sdk_new(output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_mem_info_reader_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original Debug collection under allowThreadDiskReads followed by explicit finally restore.
    pub fn read_mem_info(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_mem_info_reader_sdk_read(owner: *const c_void) -> *mut c_void; }
        let failure = unsafe { native_mem_info_reader_sdk_read(self.0.as_ptr()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original getTotalSize on this reader's last actual observation.
    pub fn total_size(&self) -> i64 {
        extern "C" { fn native_mem_info_reader_sdk_total(owner: *const c_void) -> i64; }
        unsafe { native_mem_info_reader_sdk_total(self.0.as_ptr()) }
    }
}
