// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Process.readProcLines projections; AndroidRuntime owns its unchanged parser.
use super::commands::{ascii, platform_string, string_at, NativeStrings};
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};

extern "C" {
    fn native_process_read_proc_lines_impl(file: *const c_char, names: *const c_void,
        count: usize, at: unsafe extern "C" fn(*const c_void, usize) -> *const c_char,
        output: *mut i64);
}

/// Same nullable arguments, file-before-array-length evaluation and fields order.
/// Open failure preserves the caller's output values. After open succeeds C++ clears only
/// requested entries, performs one 4095-byte read and preserves its original strtoll parsing.
/// Extra output entries are untouched; ordinary open/read failure is logged, not thrown.
pub fn read_proc_lines(file: Option<&[u16]>, fields: Option<&[Option<&[u16]>]>,
    output: Option<&mut [i64]>) -> Result<(), CallbackFailure> {
    // Original native entry checks all three null arguments before converting the filename.
    let (file, fields, output) = match (file, fields, output) {
        (Some(file), Some(fields), Some(output)) => (file, fields, output),
        _ => return Err(native_throwable_sdk::null_pointer_message(None)),
    };
    let file = platform_string(file)?;
    if fields.len() > output.len() {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&ascii(b"Array lengths differ"))));
    }
    let names = NativeStrings::new(fields, &ascii(b"Element in reqFields"))?;
    // SAFETY: the paired native projection borrows all terminated strings and this original
    // writable long-array slice only for the call; fields.len <= output.len was checked at
    // the original point. Only the synchronous string-array projection callback runs;
    // no policy callback, storage guard or second output owner is introduced.
    unsafe { native_process_read_proc_lines_impl(file.as_ptr().cast(),
        (&names as *const NativeStrings).cast(), names.len(), string_at, output.as_mut_ptr()); }
    Ok(())
}
