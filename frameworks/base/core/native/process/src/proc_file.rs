// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Process.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete Process.readProcFile/parseProcLine native projection; original C++ owns parsing.
use super::commands::platform_string;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};

/// Borrowed mutable output arrays; missing arrays have the original zero output count.
/// Holding table: strings/longs/floats / borrowed / original caller arrays / call return.
/// A decoded string replaces only its selected output slot; partial prefixes survive failure.
pub struct ProcOutputs<'a> {
    pub strings: Option<&'a mut [Option<Vec<u16>>]>,
    pub longs: Option<&'a mut [i64]>,
    pub floats: Option<&'a mut [f32]>,
}
/// Holding table: context / borrowed / this call's OutputContext / synchronous parse return;
/// setters / resident function pointers / original typed arrays / never retained by C++.
#[repr(C)]
struct NativeOutputs {
    context: *mut c_void,
    strings_count: i32,
    longs_count: i32,
    floats_count: i32,
    set_string: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
    set_long: unsafe extern "C" fn(*mut c_void, i32, i64),
    set_float: unsafe extern "C" fn(*mut c_void, i32, f32),
}
/// Holding table: arrays / borrowed / original outputs / parse return;
/// failure / member / first failed String allocation / returned error or drop.
struct OutputContext<'a> { arrays: ProcOutputs<'a>, failure: Option<CallbackFailure> }
extern "C" {
    fn native_process_read_proc_file_impl(file: *const c_char, format: *const i32,
        count: i32, outputs: *const NativeOutputs) -> i32;
    fn native_process_parse_proc_line_impl(bytes: *mut u8, start: i32, end: i32,
        format: *const i32, count: i32, outputs: *const NativeOutputs) -> bool;
    fn native_string_utf_length(text: *const c_char) -> usize;
    fn native_platform_string_decode(text: *const c_char, output: *mut u16) -> usize;
}
fn count(length: usize) -> Result<i32, CallbackFailure> {
    i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
// ABI-INTEROP: android_os_Process_parseProcLineArray
unsafe extern "C" fn set_string(context: *mut c_void, index: i32, text: *const c_char) {
    let context = &mut *context.cast::<OutputContext<'_>>();
    let length = native_string_utf_length(text);
    let mut value = Vec::new();
    let decoded = if value.try_reserve_exact(length).is_err() {
        if context.failure.is_none() { context.failure = Some(native_throwable_sdk::out_of_memory_failure()); }
        None
    } else {
        value.resize(length, 0);
        let used = native_platform_string_decode(text, value.as_mut_ptr());
        value.truncate(used);
        Some(value)
    };
    // Count and setter were paired with this same array at construction, never opaque mix-and-match.
    if let Some(strings) = context.arrays.strings.as_mut() { strings[index as usize] = decoded; }
}
// ABI-INTEROP: android_os_Process_parseProcLineArray
unsafe extern "C" fn set_long(context: *mut c_void, index: i32, value: i64) {
    let context = &mut *context.cast::<OutputContext<'_>>();
    if let Some(longs) = context.arrays.longs.as_mut() { longs[index as usize] = value; }
}
// ABI-INTEROP: android_os_Process_parseProcLineArray
unsafe extern "C" fn set_float(context: *mut c_void, index: i32, value: f32) {
    let context = &mut *context.cast::<OutputContext<'_>>();
    if let Some(floats) = context.arrays.floats.as_mut() { floats[index as usize] = value; }
}
fn native_outputs(context: &mut OutputContext<'_>) -> Result<NativeOutputs, CallbackFailure> {
    Ok(NativeOutputs {
        strings_count: count(context.arrays.strings.as_ref().map_or(0, |v| v.len()))?,
        longs_count: count(context.arrays.longs.as_ref().map_or(0, |v| v.len()))?,
        floats_count: count(context.arrays.floats.as_ref().map_or(0, |v| v.len()))?,
        context: (context as *mut OutputContext<'_>).cast(), set_string, set_long, set_float,
    })
}
/// Parses the original byte range, including String/long/float and mixed outputs.
/// Native callers must supply a valid nonnegative ordered range, as required by the
/// original JNI parser. Invalid ranges now return IndexOutOfBounds instead of invoking C++ UB.
/// The scratch sentinel is outside endIndex; all in-range input bytes keep their original value.
pub fn parse_proc_line(bytes: Option<&mut [u8]>, start: i32, end: i32,
    format: Option<&[i32]>, outputs: ProcOutputs<'_>) -> Result<bool, CallbackFailure> {
    let (bytes, format) = match (bytes, format) {
        (Some(bytes), Some(format)) => (bytes, format),
        _ => return Err(native_throwable_sdk::null_pointer_message(None)),
    };
    if start < 0 || end < start || end as usize > bytes.len() {
        return Err(native_throwable_sdk::index_out_of_bounds_message(None));
    }
    let count = count(format.len())?;
    let mut scratch = Vec::new();
    scratch.try_reserve_exact(bytes.len().checked_add(1)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    scratch.extend_from_slice(bytes);
    scratch.push(0);
    let mut context = OutputContext { arrays: outputs, failure: None };
    let native = native_outputs(&mut context)?;
    // SAFETY: exact C layout, bounded counts, paired setters and synchronous storage.
    // One sentinel covers the original parser's temporary NUL at endIndex.
    let result = unsafe { native_process_parse_proc_line_impl(scratch.as_mut_ptr(), start, end,
        format.as_ptr(), count, &native) };
    match context.failure { Some(error) => Err(error), None => Ok(result) }
}
/// Opening/reading/parsing failure remains false; only allocation failure is OOM.
/// Filename conversion occurs before array access, after original file/format null checks.
pub fn read_proc_file(file: Option<&[u16]>, format: Option<&[i32]>, outputs: ProcOutputs<'_>)
    -> Result<bool, CallbackFailure> {
    let (file, format) = match (file, format) {
        (Some(file), Some(format)) => (file, format),
        _ => return Err(native_throwable_sdk::null_pointer_message(None)),
    };
    let file = platform_string(file)?;
    let count = count(format.len())?;
    let mut context = OutputContext { arrays: outputs, failure: None };
    let native = native_outputs(&mut context)?;
    let result = unsafe { native_process_read_proc_file_impl(file.as_ptr().cast(), format.as_ptr(), count, &native) };
    if result < 0 { return Err(native_throwable_sdk::out_of_memory_failure()); }
    match context.failure { Some(error) => Err(error), None => Ok(result != 0) }
}
/// Same original all-byte, long-only consumer specialization; no separate parser or bridge.
pub fn parse_proc_line_longs(bytes: &mut Vec<u8>, format: &[i32], output: &mut [i64])
    -> Result<bool, CallbackFailure> {
    let end = count(bytes.len())?;
    parse_proc_line(Some(bytes), 0, end, Some(format),
        ProcOutputs { strings: None, longs: Some(output), floats: None })
}
/// Same long-only consumer specialization, sharing the complete parser and original C++ reader.
pub fn read_proc_file_longs(file: Option<&[u16]>, format: Option<&[i32]>, output: Option<&mut [i64]>)
    -> Result<bool, CallbackFailure> {
    read_proc_file(file, format, ProcOutputs { strings: None, longs: output, floats: None })
}
