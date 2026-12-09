// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! RuntimeInit's current system_server WTF routing. Only this owner retains the AMS edge.
//! APP IActivityManager reporting, mApplicationObject and the original early-boot default
//! ApplicationWtfHandler remain unpaired; absence of the local route covers only the
//! existing early no-receiver log fallback, not full RuntimeInit.wtf behavior.

#[cfg(not(native_framework_libcore))]
extern crate self as native_runtimeinit_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_application_error_report_crash_info;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

use native_utf16::EncodeUtf16 as _;
pub mod wtf_abi;
use native_throwable_print_abi::{BorrowedException, CallResult};
use std::sync::{Arc, Mutex};
pub use wtf_abi::SystemServerWtf;

// SYSTEM_AM / owned actual AMS receiver / original process service edge / process termination.
static SYSTEM_AM: Mutex<Option<Arc<dyn SystemServerWtf>>> = Mutex::new(None);
extern "C" {
    fn getpid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn _exit(status: i32) -> !;
}

/// Installs the actual AMS service edge once; a rejected owner is retired outside the lock.
pub fn install_system_server(owner: Box<dyn SystemServerWtf>) -> Result<(), i32> {
    let mut route = SYSTEM_AM.lock().unwrap_or_else(|error| error.into_inner());
    if route.is_some() {
        drop(route);
        drop(owner);
        return Err(-17);
    }
    *route = Some(Arc::from(owner));
    Ok(())
}
/// The existing UTF-8 convenience caller; original String fields are transported as UTF-16.
pub fn report(tag: &str, message: &str, stack: &str, system: bool) {
    let route = SYSTEM_AM
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let Some(route) = route else {
        crate::native_log_output::error(
            crate::native_log_output::SYSTEM,
            "AndroidRuntime",
            &format!("Original WTF:\n{stack}"),
        );
        return;
    };
    let result = route.handle(
        Some(&tag.to_utf16_vec()),
        Some(&message.to_utf16_vec()),
        &stack.to_utf16_vec(),
        system,
        unsafe { getpid() },
    );
    match result {
        0 | -32 => {}
        1 => unsafe {
            kill(getpid(), 9);
            _exit(10);
        },
        error => {
            crate::native_log_output::error(
                crate::native_log_output::SYSTEM,
                "AndroidRuntime",
                &format!("Error reporting WTF: native status {error}"),
            );
            crate::native_log_output::error(
                crate::native_log_output::SYSTEM,
                "AndroidRuntime",
                &format!("Original WTF:\n{stack}"),
            );
        }
    }
}

unsafe fn discard_output(result: CallResult) {
    match result {
        CallResult::Format(failure) => {
            if !failure.payload.is_null() {
                failure.destroy.expect("original format failure owner")(failure.payload);
            }
        }
        CallResult::Print(result) => {
            for failure in [
                result.primary.output.failure,
                result.suppressed.output.failure,
            ] {
                if !failure.payload.is_null() {
                    failure.destroy.expect("original output failure owner")(failure.payload);
                }
            }
        }
        _ => {}
    }
}

unsafe fn log_original(exception: BorrowedException) -> CallResult {
    match crate::native_log_output::write_exception_utf16(
        crate::native_log_output::SYSTEM,
        6,
        &"AndroidRuntime".to_utf16_vec(),
        &"Original WTF:".to_utf16_vec(),
        exception,
    ) {
        Ok(_) => CallResult::Complete,
        Err(failure) => failure,
    }
}

unsafe fn report_failure(
    exception: BorrowedException,
    detail: &str,
    printing: Option<CallResult>,
) -> CallResult {
    // The existing output ABI has its original owned failure but no secondary Throwable
    // readout. Keep that boundary explicit rather than inventing a class/stack for the catch.
    crate::native_log_output::error(crate::native_log_output::SYSTEM, "AndroidRuntime", detail);
    if let Some(printing) = printing {
        discard_output(printing);
    }
    log_original(exception)
}

/// Original captured Throwable report with nullable UTF-16 tag and CrashInfo fields.
/// # Safety
/// Exception/cause leases and operations stay live through this synchronous call.
pub unsafe fn report_exception_units(
    tag: Option<&[u16]>,
    exception: BorrowedException,
    system: bool,
) -> CallResult {
    let route = SYSTEM_AM
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let Some(route) = route else {
        return match log_original(exception) {
            CallResult::Complete => CallResult::Complete,
            failure => report_failure(exception,
                "Error reporting WTF: original output failure; secondary Throwable readout unavailable", Some(failure)),
        };
    };
    let crash = match crate::native_application_error_report_crash_info::CrashInfo::from_exception(exception) {
        Ok(crash) => crash,
        Err(failure) => return report_failure(exception,
            "Error reporting WTF: original CrashInfo construction failure; secondary Throwable readout unavailable", Some(failure)),
    };
    match route.handle(
        tag,
        crash.message.as_deref(),
        &crash.stack,
        system,
        getpid(),
    ) {
        0 | -32 => CallResult::Complete,
        1 => {
            kill(getpid(), 9);
            _exit(10);
        }
        error => report_failure(
            exception,
            &format!("Error reporting WTF: native status {error}"),
            None,
        ),
    }
}


/// Same default WTF route for a flat Native diagnostic and its original Log capture.
/// # Safety
/// The same report/cause descriptions, captures and canonical printer are retained until
/// RETURN; all fields are actual diagnostic data, never synthetic Java root/type facts.
#[allow(clippy::result_large_err)]
pub unsafe fn report_native_units(tag: Option<&[u16]>,
    description: &native_throwable_text_abi::Description, trace: *const std::ffi::c_void,
    cause: &native_throwable_text_abi::Description, cause_trace: *const std::ffi::c_void,
    render: unsafe fn(&native_throwable_text_abi::Description, *const std::ffi::c_void,
        &native_throwable_print_abi::PrintStreamOrWriter) -> CallResult,
    system: bool) -> CallResult {
    let log_original = || {
        crate::native_log_output::printlns_native_with(crate::native_log_output::SYSTEM, 6,
            Some(&"AndroidRuntime".to_utf16_vec()), Some(&"Original WTF:".to_utf16_vec()),
            |target| crate::native_application_error_report_crash_info::print_native_diagnostic(
                description, trace, cause, cause_trace, render, target))
            .map_or_else(|failure| failure, |_| CallResult::Complete)
    };
    let report_failed = |detail: &str, printing: Option<CallResult>| {
        crate::native_log_output::error(crate::native_log_output::SYSTEM, "AndroidRuntime", detail);
        if let Some(printing) = printing { discard_output(printing); }
        log_original()
    };
    let route = SYSTEM_AM.lock().unwrap_or_else(|error| error.into_inner()).clone();
    let Some(route) = route else {
        return match log_original() {
            CallResult::Complete => CallResult::Complete,
            failure => report_failed("Error reporting WTF: original Native output failure", Some(failure)),
        };
    };
    let crash = match crate::native_application_error_report_crash_info::CrashInfo::from_native(
        description, trace, cause, cause_trace, render) {
        Ok(crash) => crash,
        Err(failure) => return report_failed(
            "Error reporting WTF: original Native CrashInfo construction failure", Some(failure)),
    };
    match route.handle(tag, crash.message.as_deref(), &crash.stack, system, getpid()) {
        0 | -32 => CallResult::Complete,
        1 => { kill(getpid(), 9); _exit(10); }
        error => report_failed(&format!("Error reporting WTF: native status {error}"), None),
    }
}
