// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Process.getPidsForCommands; the one AndroidRuntime C++ query owns /proc I/O.
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};

extern "C" {
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_process_get_pids_for_commands_impl(names: *const c_void, count: usize,
        at: unsafe extern "C" fn(*const c_void, usize) -> *const c_char,
        result: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, bool, *const i32, usize));
}

pub(super) const fn ascii<const N: usize>(input: &[u8; N]) -> [u16; N] {
    let mut output = [0; N];
    let mut index = 0;
    while index < N { output[index] = input[index] as u16; index += 1; }
    output
}

pub(super) fn platform_string(input: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    // Same GetStringUTFChars codec: encoded NUL, four-byte supplementary characters,
    // and preserved isolated surrogates. These two passes borrow the same immutable value.
    let length = unsafe { native_platform_string_encoded_length(input.as_ptr(), input.len()) };
    let capacity = length.checked_add(1)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.resize(capacity, 0);
    // SAFETY: capacity is the same codec's exact byte count plus its terminating NUL;
    // the input remains immutable and the native encoder retains neither span.
    unsafe { native_platform_string_encode(input.as_ptr(), input.len(), bytes.as_mut_ptr().cast()); }
    Ok(bytes)
}

/// Holding table: .0 / owned member / original terminated platform strings /
/// synchronous readProcLines/getPidsForCommands call return; C++ retains no pointer.
pub(super) struct NativeStrings(Vec<Vec<u8>>);
impl NativeStrings {
    pub(super) fn new(values: &[Option<&[u16]>], null_message: &[u16])
        -> Result<Self, CallbackFailure> {
        let mut encoded = Vec::new();
        for value in values {
            let value = value.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(null_message)))?;
            let bytes = platform_string(value)?;
            encoded.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            encoded.push(bytes);
        }
        Ok(Self(encoded))
    }
    pub(super) fn len(&self) -> usize { self.0.len() }
}

// SAFETY: the native helper invokes this only with index < the passed length; this
// array and every terminated string remain borrowed until the synchronous query returns.
// ABI-INTEROP: android_os_Process_getPidsForCommands, android_os_Process_readProcLines
pub(super) unsafe extern "C" fn string_at(context: *const c_void, index: usize) -> *const c_char {
    (&*context.cast::<NativeStrings>()).0[index].as_ptr().cast()
}

// ABI-INTEROP: android_os_Process_getPidsForCommands
unsafe extern "C" fn receive_pids(output: *mut c_void, present: bool, pids: *const i32, length: usize) {
    let result = if !present { Ok(None) } else {
        // Original NewIntArray follows the completed query and closed /proc directory.
        let mut values = Vec::new();
        match values.try_reserve_exact(length) {
            Err(_) => Err(native_throwable_sdk::out_of_memory_failure()),
            Ok(()) => {
                if length != 0 { values.extend_from_slice(std::slice::from_raw_parts(pids, length)); }
                Ok(Some(values))
            }
        }
    };
    *output.cast::<Option<Result<Option<Vec<i32>>, CallbackFailure>>>() = Some(result);
}

/// Same Process native operation and argument order: null array/element throw NPE;
/// inability to open /proc returns null, while a successful empty query returns an empty array.
/// C++ retains readdir order, cmdline truncation, exact matching and per-file close behavior.
pub fn get_pids_for_commands(commands: Option<&[Option<&[u16]>]>)
    -> Result<Option<Vec<i32>>, CallbackFailure> {
    let commands = commands.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    let names = NativeStrings::new(commands, &ascii(b"Element in commandNames"))?;
    let mut result: Option<Result<Option<Vec<i32>>, CallbackFailure>> = None;
    // SAFETY: native owns only temporary query data. names and the writable output slot
    // remain live across all callbacks, including the final array-allocation failure.
    unsafe { native_process_get_pids_for_commands_impl(
        (&names as *const NativeStrings).cast(), names.len(), string_at,
        (&mut result as *mut Option<Result<Option<Vec<i32>>, CallbackFailure>>).cast(), receive_pids); }
    result.expect("Process synchronous command query completion")
}
