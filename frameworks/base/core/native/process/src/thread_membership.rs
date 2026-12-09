// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Process.isThreadInProcess: same StrictMode lease and Libcore.os access.
//! Argument spelling follows Process.java; AMS deliberately passes (pid, tid).
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::{NativeStrictMode, NativeStrictModeError};
use native_thread_abi::UncaughtFailure;
use native_throwable_print_abi::BorrowedException;

/// Reads the original proc/task path with disk reads permitted only for this call.
/// Runtime policy failures are caught as Exception; opaque or Error failures propagate.
pub fn is_thread_in_process(tid: i32, pid: i32) -> Result<bool, CallbackFailure> {
    let policy = NativeStrictMode::allow_thread_disk_reads()
        .map_err(NativeStrictModeError::into_callback_failure)?;
    let path: Vec<u16> = format!("/proc/{tid}/task/{pid}").to_utf16_vec();
    #[cfg(native_framework_libcore)]
    let completion = crate::native_core_oj::native_core_libart::native_block_guard_os::access_path(&path, 0);
    #[cfg(not(native_framework_libcore))]
    let completion = unsafe {
        native_block_guard_os_abi::native_block_guard_os_access(path.as_ptr(), path.len(), 0)
    };
    let result = match completion.kind {
        0 => Ok(true),
        1 => {
            // Os.access constructs the actual ErrnoException before Process's catch.
            drop(native_errno_exception_message::ErrnoException::new("access", completion.errno));
            Ok(false)
        },
        3 => Err(native_throwable_sdk::out_of_memory_failure()),
        4 => Ok(false), // Original null-path NPE is an Exception; this path is non-null.
        5 => {
            let mut original = UncaughtFailure::success();
            original.error = native_thread_abi::Failure {
                payload: completion.policy.payload, destroy: completion.policy.destroy,
                describe: completion.policy.describe,
            };
            if !completion.policy.readout.is_null() {
                original.readout = unsafe { *completion.policy.readout.cast::<BorrowedException>() };
                original.thread_death = original.readout.operations.thread_death;
            }
            let caught = completion.policy.runtime_exception == 1
                || (!original.readout.context.is_null()
                    && original.readout.operations.runtime_exception);
            let failure = unsafe { CallbackFailure::from_uncaught(original) };
            if caught { drop(failure); Ok(false) } else { Err(failure) }
        },
        _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Original Os.access completion is not implemented"))),
    };
    policy.finish().map_err(NativeStrictModeError::into_callback_failure)?;
    result
}
