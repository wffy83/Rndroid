// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Debug.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Debug.getCallers(depth), using Thread's owned current Native stack.
//! Java class/source-line metadata is not synthesized: the available Native function
//! name is printed, with an unknown line (-1). A missing function remains unknown.

#[cfg(not(native_framework_libcore))]
extern crate self as native_debug_callers;

use native_handler_runtime::CallbackFailure;
use native_thread_client::StackTrace;

#[derive(Debug)]
enum CallersFailure {
    IncompleteUnwind { code: u32, address: u64 },
    MissingFrame { index: usize, count: usize },
    HelperFrameNotFound,
}

impl std::fmt::Display for CallersFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IncompleteUnwind { code, address } => write!(formatter,
                "Debug.getCallers: incomplete Native unwind ({code}, address {address:#x})"),
            Self::MissingFrame { index, count } => write!(formatter,
                "Debug.getCallers: missing Native frame {index} of {count}"),
            Self::HelperFrameNotFound => formatter.write_str(
                "Debug.getCallers: own Native frame could not be located"),
        }
    }
}

impl std::error::Error for CallersFailure {}

/// Captures once on the calling thread and formats callers in outward stack order.
///
/// Like Debug.java's index-4 rule, the first reported frame is the caller of the method
/// that called this helper. That direct method must retain its real Native frame
/// (`inline(never)` at the diagnostic call site). Capture/SDK frames are located through
/// this function's actual code address, not a fixed VM/FFI frame count or a caller name.
/// Unknown Native function names/lines are not Java metadata; only actual frame-count
/// exhaustion produces the original bottom text. An incomplete or unlocatable capture
/// escapes as an owned Native failure instead of a successful invented stack.
#[inline(never)]
pub fn get_callers(depth: i32) -> Result<Vec<u16>, CallbackFailure> {
    let trace = StackTrace::capture().ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let info = trace.info();
    if info.error != 0 {
        return Err(CallbackFailure::new(CallersFailure::IncompleteUnwind {
            code: info.error, address: info.error_address,
        }));
    }
    // The original still obtains the Thread stack for a nonpositive depth.
    if depth <= 0 { return Ok(Vec::new()); }

    let address = get_callers as usize as u64;
    // ARM function pointers encode Thumb state; captured instruction addresses do not.
    #[cfg(target_arch = "arm")]
    let address = address & !1;
    let mut helper_index = None;
    for index in 0..info.count {
        let frame = trace.frame(index).ok_or_else(|| CallbackFailure::new(
            CallersFailure::MissingFrame { index, count: info.count }))?;
        // Thread's unwinder applies the same return-PC adjustment to pc and to the
        // ELF lookup that produces function_offset. Their difference is the code start.
        if frame.pc.checked_sub(frame.function_offset) == Some(address) {
            helper_index = Some(index);
            break;
        }
    }
    let helper_index = helper_index.ok_or_else(||
        CallbackFailure::new(CallersFailure::HelperFrameNotFound))?;
    let first_caller = helper_index + 2;
    let mut output = Vec::new();
    for offset in 0..depth as usize {
        let index = first_caller + offset;
        if index >= info.count {
            output.extend("<bottom of call stack> ".encode_utf16());
            continue;
        }
        let frame = trace.frame(index).ok_or_else(|| CallbackFailure::new(
            CallersFailure::MissingFrame { index, count: info.count }))?;
        if frame.function.is_empty() {
            output.extend("<unknown>".encode_utf16());
        } else {
            output.extend(String::from_utf8_lossy(frame.function).encode_utf16());
        }
        output.extend(":-1 ".encode_utf16());
    }
    // Every borrowed frame is consumed above; only the UTF-16 value escapes. The one
    // original Thread trace is released here, including on every error return.
    Ok(output)
}
