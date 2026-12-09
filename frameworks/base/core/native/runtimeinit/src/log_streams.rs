// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! RuntimeInit.redirectLogStreams, not commonInit. Original ZygoteInit calls this after fork.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_android_print_stream as log;
use crate::native_system_output::{self, OutputLease};
use native_system_output_abi::CallResult;
/// Must run after System initialization, at the original RuntimeInit/ZygoteInit entry.
/// An unchecked close failure stops the sequence without rollback. Both fields remain shared
/// System fields; this owner keeps no copies or separate output registry.
pub(crate) fn redirect_log_streams() -> CallResult {
    unsafe {
        for (stderr, priority, tag) in [(false, 4, "System.out"), (true, 5, "System.err")] {
            let old = OutputLease::acquire(stderr);
            let result = old.close();
            drop(old);
            if !matches!(result, CallResult::Complete) {
                return result;
            }
            let stream = log::output(priority, tag.to_utf16_vec());
            native_system_output::publish(stderr, stream);
        }
    }
    CallResult::Complete
}
