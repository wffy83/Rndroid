// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ProcStatsUtil.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/os/ProcStatsUtil.java.
//! Stateless proc reads: no object, retained input, cache, registration or new authority.
//! The original Core input owns the FD until explicit TWR close, before policy restoration.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_proc_stats_util;
#[cfg(not(native_framework_libcore))]
extern crate native_strictmode_runtime;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_oj::native_file_input_stream::{Error as InputError, FileInputStream};
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::NativeStrictMode;

const READ_SIZE: usize = 1024;

/// Original readNullSeparatedFile: double NUL ends the value; a single trailing NUL
/// becomes a space, as in the implementation (despite its broader Javadoc).
pub fn read_null_separated_file(path: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let Some(mut value) = read_single_line_proc_file(path)? else { return Ok(None); };
    if let Some(end) = value.windows(2).position(|pair| pair == [0, 0]) { value.truncate(end); }
    for unit in &mut value { if *unit == 0 { *unit = 32; } }
    Ok(Some(value))
}

/// Original newline-terminated read; empty input succeeds with an empty String value.
pub fn read_single_line_proc_file(path: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    read_terminated_proc_file(path, b'\n')
}

fn stream_failure(error: InputError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}

/// Original readTerminatedProcFile. Only IOException is converted to null; policy,
/// allocation and decoder errors keep their actual producer through the caller's catch.
pub fn read_terminated_proc_file(path: &[u16], terminator: u8)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    let policy = NativeStrictMode::allow_thread_disk_reads().map_err(|e| e.into_callback_failure())?;
    let result = (|| {
        let input = match FileInputStream::open(path) {
            Ok(input) => input,
            Err(error) if error.is_io() => return Ok(None),
            Err(error) => return Err(stream_failure(error)),
        };
        let read = (|| {
            let mut bytes = Vec::new();
            let mut buffer = [0; READ_SIZE];
            loop {
                let count = input.read(&mut buffer).map_err(stream_failure)?;
                if count <= 0 { break; }
                let buffer = &buffer[..count as usize];
                let end = buffer.iter().position(|byte| *byte == terminator);
                if bytes.is_empty() && end.is_some() {
                    return native_core_libart::native_string_factory_owner::from_utf8_bytes(
                        Some(&buffer[..end.expect("terminator was found")])).map(Some);
                }
                let chunk = &buffer[..end.unwrap_or(buffer.len())];
                bytes.try_reserve(chunk.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                bytes.extend_from_slice(chunk);
                if end.is_some() { break; }
            }
            native_core_libart::native_string_factory_owner::from_utf8_bytes(Some(&bytes)).map(Some)
        })();
        let close = input.close().map_err(stream_failure);
        // TWR suppresses close on the same primary before the IOException catch.
        let result = match (read, close) {
            (result, Ok(())) => result,
            (Ok(_), Err(close)) => Err(close),
            (Err(primary), Err(close)) => Err(native_throwable_sdk::suppress_close(primary, close)),
        };
        match result {
            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::IOException) => Ok(None),
            other => other,
        }
    })();
    policy.finish().map_err(|e| e.into_callback_failure())?;
    result
}
