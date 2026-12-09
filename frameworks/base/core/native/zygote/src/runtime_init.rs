// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
//   Copyright (C) 2006 The Android Open Source Project

//! ZygoteInit.zygoteInit/main: post-fork RuntimeInit calls and the outer startup catch.
//! This prefix does not claim full commonInit/applicationInit or Binder readiness.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_thread_client::{UncaughtFailure, OutputResult, output_failure_to_uncaught, pend_uncaught};

use crate::native_runtimeinit_log_streams::redirect_log_streams;
use crate::native_runtimeinit_uncaught_handlers::common_init_prefix;

unsafe fn startup_catch(mut failure: UncaughtFailure) -> bool {
    // ZygoteInit.main logs before rethrow/finally. The native socket ownership has already
    // been closed/restored by the specialized child path; the launcher owns final detach.
    if failure.readout.context.is_null() {
        crate::native_log_output::error(0, "Zygote",
            "System zygote died with fatal exception: original output failure retained; Throwable readout unavailable");
    } else {
        let tag: Vec<u16> = "Zygote".to_utf16_vec();
        let text: Vec<u16> = "System zygote died with fatal exception".to_utf16_vec();
        if let Err(logging_failure) = crate::native_log_output::write_exception_utf16(0, 6, &tag, &text,
            failure.readout) {
            // A failure inside the original catch's Log.e replaces the pending exception.
            failure.error.destroy.expect("original startup error owner")(failure.error.payload);
            failure = output_failure_to_uncaught(logging_failure);
        }
    }
    pend_uncaught(failure);
    false
}

/// Run the admitted original pre-Binder initialization for the specialized main thread.
/// False means the original failure is pending: return immediately to launcher detach.
/// True completes this prefix only, not the still-unimplemented commonInit remainder.
/// # Safety
/// Called once in the single-threaded specialized child after inherited System/Thread init;
/// all owner DSOs and callback code stay loaded until process exit.
pub unsafe fn initialize_runtime_prefix() -> bool {
    match redirect_log_streams() {
        OutputResult::Complete => {}
        failure => return startup_catch(output_failure_to_uncaught(failure)),
    }
    let failure = common_init_prefix();
    if !failure.error.payload.is_null() { return startup_catch(failure); }
    true
}
