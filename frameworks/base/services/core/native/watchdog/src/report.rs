// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/Watchdog.java
// Copyright (C) 2008 The Android Open Source Project

//! Watchdog.logWatchog's owner-controlled event, trace, PSI, stack and bounded DropBox order.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock, thread_construction_failure, thread_start_failure, uncaught_failure,
    StackDump, TimeoutEffects, TimeoutReport, Watchdog};
use native_framework::native_handler_runtime::{uptime_millis, CallbackFailure};
use native_framework::native_process_cpu_tracker_client::ProcessCpuTracker;
use native_thread_client::{Run, Thread, TimedJoinError, UncaughtFailure};
use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

extern "C" {
    fn native_watchdog_log_half_stats();
    fn native_watchdog_log_full_event_and_stats(subject: *const u8, len: usize);
}

struct DropboxCall {
    watchdog: Arc<Watchdog>,
    tag: String,
    report: String,
    stack: Option<PathBuf>,
    error_id: String,
}

unsafe extern "C" fn release_dropbox_call(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<DropboxCall>()));
}

unsafe extern "C" fn run_dropbox_call(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let call = &*context.cast::<DropboxCall>();
    // The thread checks Watchdog.mActivity at execution time, not when it was enqueued.
    let activity_manager = lock(&call.watchdog.activity_manager).clone();
    let Some(activity_manager) = activity_manager else { return UncaughtFailure::success(); };
    match activity_manager.add_error_to_dropbox(&call.tag, &call.report,
        call.stack.as_ref(), &call.error_id) {
        Ok(()) => UncaughtFailure::success(),
        Err(error) => uncaught_failure(error),
    }
}

pub(super) fn write_sysrq(letter: u8) {
    let result = File::create("/proc/sysrq-trigger")
        .and_then(|mut file| file.write_all(&[letter]));
    if let Err(error) = result {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog",
            &format!("Failed to write to /proc/sysrq-trigger: {error}"));
    }
}

impl Watchdog {
    pub(super) fn log_watchdog(self: &Arc<Self>, timeout: &TimeoutReport,
        effects: &Arc<dyn TimeoutEffects>) -> Result<Option<PathBuf>, CallbackFailure> {
        // CriticalEventLog's trace text excludes this timeout, even when a concurrent load or
        // producer appends during the subsequent report. Do not take a second snapshot later.
        let events = crate::native_critical_event_log::CriticalEventLog::process_shared()
            .map_err(CallbackFailure::new)?;
        let critical_events = events.log_lines_for_system_server_trace_file();
        let error_id = self.trace_error_logger.generate_error_id();
        if self.trace_error_logger.is_add_error_id_enabled() {
            self.trace_error_logger.add_process_info_and_error_id_to_trace(
                "system_server", std::process::id() as i32, error_id);
            self.trace_error_logger.add_subject_to_trace(&timeout.subject, error_id);
        }
        let tag = if timeout.half_watchdog {
            events.log_half_watchdog(&timeout.subject);
            unsafe { native_watchdog_log_half_stats(); }
            "pre_watchdog"
        } else {
            events.log_watchdog(&timeout.subject, &error_id.to_string());
            unsafe { native_watchdog_log_full_event_and_stats(
                timeout.subject.as_ptr(), timeout.subject.len()); }
            "watchdog"
        };

        let anr_time = uptime_millis() as i64;
        let mut report = crate::native_resource_pressure_util::current_psi_state()
            .map_err(|error| error.into_callback_failure())?;
        let cpu = ProcessCpuTracker::new(false);
        // Java evaluates getInterestingNativePids() before entering StackTracesDumpHelper.
        // The Watchdog owner gathers AIDL/HIDL/command PIDs; the AMS helper only dumps them.
        let native_pids = super::native_pids::interesting_native_pids()?;
        let StackDump { trace_file, creation_exception } = effects.dump_stack_traces(
            &timeout.pids, &native_pids, &cpu, &timeout.subject, &critical_events)?;
        let diagnostic_stack = trace_file.clone();
        // SystemClock.sleep ignores interruptions while satisfying the uptime duration, then
        // restores the current Thread interrupt bit for its next interruptible operation.
        native_framework::native_system_clock_client::sleep(5_000).map_err(CallbackFailure::new)?;
        cpu.update()?;
        // Use the existing Core owner body so Calendar/Locale failures keep their actual
        // carrier. No second formatter/tracker is initialized to reconstruct a failure.
        let cpu_state = match unsafe {
            native_framework::native_process_cpu_tracker::print_current_state_original(
                cpu.owner_handle(), anr_time)
        } {
            Ok(state) => state,
            Err(error) => {
                let original = crate::native_stack_traces_dump_helper::date_failure(error);
                // This is the same live client used for the dump and final CPU sample.
                // An escaped formatter failure keeps it through its final release.
                return Err(original);
            }
        };
        report.push_str(&cpu_state);
        report.push_str(&creation_exception);
        if !timeout.half_watchdog {
            write_sysrq(b'w');
            write_sysrq(b'l');
        }

        // Original Watchdog starts a plain Thread and waits at most two seconds. The thread
        // continues on timeout; before Watchdog.init the AMS callback observes null mActivity.
        let payload = Box::into_raw(Box::new(DropboxCall {
            watchdog: Arc::clone(self), tag: tag.to_owned(), report,
            stack: trace_file, error_id: error_id.to_string(),
        }));
        let body = Run { context: payload.cast(), invoke: run_dropbox_call,
            release: release_dropbox_call };
        let name = "watchdogWriteToDropbox".to_utf16_vec();
        let thread = match unsafe { Thread::create_named(&name, 0, Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_dropbox_call(body.context); }
                return Err(thread_construction_failure(error));
            }
        };
        let started = unsafe { thread.start() };
        if started.code != 0 {
            return Err(thread_start_failure(started, "watchdogWriteToDropbox"));
        }
        match thread.join_millis(2_000) {
            Ok(()) | Err(TimedJoinError::Interrupted) => {}
            Err(TimedJoinError::NegativeMillis(_)) => unreachable!("positive join timeout"),
        }
        Ok(diagnostic_stack)
    }
}
