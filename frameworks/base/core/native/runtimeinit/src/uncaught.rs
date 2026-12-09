// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! RuntimeInit.java LoggingHandler / KillApplicationHandler and commonInit's first statements.
//! Thread owns the installed fields; the two capabilities retain the SAME LoggingHandler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "time_zone.rs"]
mod time_zone;
extern "C" {
    // Only the original counter operation is needed here; other RuntimeInit fields are
    // accessed through their existing stateless client, not copied into this implementation.
    fn native_runtimeinit_increment_system_crash_count() -> bool;
}
use crate::native_runtimeinit_managed_crash::{runtime_init_managed_crash, RuntimeInitCrashConstructionError,
    RuntimeInitCrashReportError, RuntimeInitManagedCrashReport, RuntimeInitParcelableCrashInfo};
use native_thread_client::{DispatchResult, Thread, UncaughtFailure, UncaughtHandler};
use native_throwable_print_abi::{CallResult, FormatCode};
use std::ffi::c_void;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

struct LoggingHandler {
    triggered: AtomicBool,
    class_name: Vec<u16>,
}
struct KillApplicationHandler {
    logging: Arc<LoggingHandler>,
    class_name: Vec<u16>,
}

// Original ignored logging catches. Raw output results own their primary AND suppressed
// failures; discarding the enum alone would leak them. This never consumes the input Throwable.
unsafe fn discard_output(result: CallResult) {
    match result {
        CallResult::Format(failure) => {
            if !failure.payload.is_null() {
                failure.destroy.expect("format failure owner")(failure.payload);
            }
        }
        CallResult::Print(result) => {
            for failure in [result.primary.output.failure, result.suppressed.output.failure] {
                if !failure.payload.is_null() {
                    failure.destroy.expect("output failure owner")(failure.payload);
                }
            }
        }
        _ => {}
    }
}

impl LoggingHandler {
    unsafe fn log(&self, thread: *const c_void, error: &UncaughtFailure) -> CallResult {
        self.triggered.store(true, Ordering::SeqCst);
        let runtime = runtime_init_managed_crash();
        if runtime.is_crashing() { return CallResult::Complete; }
        extern "C" { fn getuid() -> u32; fn getpid() -> i32; }
        let system = runtime.application_object().is_none() && getuid() == 1000;
        // t.getName(), not currentThread(): direct default-handler calls can pass another t.
        let thread = Thread::acquire(thread);
        let name = match thread.identity() {
            Some((_, name)) => name,
            None => {
                runtime.log_reporting_failure(&"Native Thread constructor metadata unavailable");
                return CallResult::FormatCode(FormatCode::UnsupportedReadout);
            }
        };
        let mut text: Vec<u16> = if system { "*** FATAL EXCEPTION IN SYSTEM PROCESS: " }
            else { "FATAL EXCEPTION: " }.to_utf16_vec();
        text.extend_from_slice(&name);
        if !system {
            let process = crate::native_activity_thread_current_abi::current_process_name();
            let pid = getpid();
            text.push(10);
            if let Some(process) = process {
                text.extend("Process: ".encode_utf16());
                text.extend_from_slice(&process);
                text.extend(", ".encode_utf16());
            }
            text.extend(format!("PID: {pid}").encode_utf16());
        }
        let tag: Vec<u16> = "AndroidRuntime".to_utf16_vec();
        let result = if error.readout.context.is_null() {
            text.push(10);
            text.extend("Native callback failure".encode_utf16());
            if let Some(description) = native_failure_message(error) {
                text.extend(": ".encode_utf16());
                text.extend(description);
            }
            crate::native_log_output::printlns_native_with(4, 6, Some(&tag), Some(&text), |target| {
                match error.print_stack {
                    Some(print) => match print(error.error.payload, target) {
                        CallResult::FormatCode(FormatCode::UnsupportedReadout) => CallResult::Complete,
                        result => result,
                    },
                    None => CallResult::Complete,
                }
            })
        } else {
            crate::native_log_output::write_exception_utf16(4, 6, &tag, &text, error.readout)
        };
        if let Err(failure) = result {
            return failure;
        }
        if system && !native_runtimeinit_increment_system_crash_count() {
            // Existing property bridge still lacks its original exception readout. Do not
            // claim success or invent a Throwable at this downstream reporting boundary.
            runtime.log_reporting_failure(&"Native crash-count property failure readout unavailable");
            return CallResult::FormatCode(FormatCode::UnsupportedReadout);
        }
        CallResult::Complete
    }
}

unsafe fn native_failure_message(error: &UncaughtFailure) -> Option<Vec<u16>> {
    unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, len: usize) {
        if len != 0 {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len));
        }
    }
    let describe = error.error.describe?;
    let mut description = Vec::new();
    describe(error.error.payload, (&mut description as *mut Vec<u8>).cast(), append);
    Some(String::from_utf8_lossy(&description).to_utf16_vec())
}

unsafe extern "C" fn logging_invoke(context: *mut c_void, thread: *const c_void,
    error: *const UncaughtFailure) -> DispatchResult {
    DispatchResult::Output((*context.cast::<LoggingHandler>()).log(thread, &*error))
}
unsafe extern "C" fn logging_release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<LoggingHandler>()));
}
unsafe extern "C" fn kill_release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<KillApplicationHandler>()));
}
unsafe extern "C" fn kill_invoke(context: *mut c_void, thread: *const c_void,
    error: *const UncaughtFailure) -> DispatchResult {
    let handler = &*context.cast::<KillApplicationHandler>();
    if !handler.logging.triggered.load(Ordering::SeqCst) {
        discard_output(handler.logging.log(thread, &*error));
    }
    let runtime = runtime_init_managed_crash();
    if let Some(crash) = runtime.begin_uncaught_crash() {
        runtime.stop_current_profiling();
        match crash.report_with(|| RuntimeInitParcelableCrashInfo::from_uncaught(&*error,
            || native_failure_message(&*error))) {
            Ok(RuntimeInitManagedCrashReport::Reported) => {}
            Ok(RuntimeInitManagedCrashReport::Failed(error)) => {
                if !error.is_dead_object() { runtime.log_reporting_failure(&error); }
            }
            Err(RuntimeInitCrashReportError::Lookup(error)) => {
                runtime.log_reporting_failure(&error);
            }
            Err(RuntimeInitCrashReportError::Construction(RuntimeInitCrashConstructionError::Printing(failure))) => {
                let detail = match &failure {
                    CallResult::FormatCode(code) => {
                        let detail = match code {
                            FormatCode::Complete => "incomplete output",
                            FormatCode::Allocation => "allocation failed",
                            FormatCode::InvalidNativeText => "invalid native frame text",
                            FormatCode::UnsupportedReadout => "unsupported exception readout",
                        };
                        format!("CrashInfo output failed: {detail}")
                    }
                    CallResult::Format(_) => "CrashInfo formatter returned an exception".to_owned(),
                    CallResult::Print(_) => "CrashInfo writer returned an exception".to_owned(),
                    _ => "CrashInfo output returned an incomplete result".to_owned(),
                };
                runtime.log_reporting_failure(&detail);
                discard_output(failure);
            }
            Err(RuntimeInitCrashReportError::Construction(RuntimeInitCrashConstructionError::InvalidReport(error))) => {
                runtime.log_reporting_failure(&error);
            }
        }
    }
    // Also reached on recursive mCrashing and all reporting errors. Preserve Runtime.exit's
    // already-closing return / original hook failure rather than imposing _exit or -> !.
    runtime.finish_uncaught_crash()
}

/// Install the original commonInit pre/default pair, in that order, once at the post-fork
/// process entry before Binder or service threads. This is not full commonInit readiness.
/// # Safety
/// Thread's shared runtime is initialized and callback code stays loaded for process lifetime.
unsafe fn install_uncaught_handlers() {
    let logging = Arc::new(LoggingHandler {
        triggered: AtomicBool::new(false),
        class_name: "com.android.internal.os.RuntimeInit$LoggingHandler".to_utf16_vec(),
    });
    let pre = UncaughtHandler {
        context: Arc::into_raw(logging.clone()).cast_mut().cast(),
        invoke: logging_invoke, release: logging_release,
        class: LOGGING_HANDLER_CLASS.identity(),
        class_name: logging.class_name.as_ptr(), class_name_length: logging.class_name.len(),
    };
    Thread::set_uncaught_pre_handler(Some(pre));
    let kill = Box::new(KillApplicationHandler {
        logging,
        class_name: "com.android.internal.os.RuntimeInit$KillApplicationHandler".to_utf16_vec(),
    });
    let default = UncaughtHandler {
        class_name: kill.class_name.as_ptr(), class_name_length: kill.class_name.len(),
        class: KILL_HANDLER_CLASS.identity(),
        context: Box::into_raw(kill).cast(), invoke: kill_invoke, release: kill_release,
    };
    Thread::set_default_uncaught_handler(Some(default));
}

static LOGGING_HANDLER_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
static KILL_HANDLER_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

/// Original commonInit prefix: both handlers, then the time-zone supplier and invalidation.
/// No initialized flag is published: JUL/HTTP/socket-tagging consumers remain separately scoped.
/// # Safety
/// Post-fork process entry before Binder/service threads, with Thread/System initialized.
pub(crate) unsafe fn common_init_prefix() -> UncaughtFailure {
    install_uncaught_handlers();
    time_zone::install_time_zone_supplier()
}
