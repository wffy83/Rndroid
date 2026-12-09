// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/TimeoutRecord.java
// Copyright (C) 2022 The Android Open Source Project

//! Original com.android.internal.os.anr.AnrLatencyTracker, held by the same TimeoutRecord.
//! Plain fields use independent relaxed loads/stores, not atomic read-modify-write: original
//! caller serialization still applies. Original volatile fields/AtomicIntegers are sequentially
//! consistent. No tracker storage lock spans Trace, stats, callbacks or object retirement.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use crate::native_framework_stats_log_job_client::{anr_latency_reported, AnrLatencyReported};
use native_handler_runtime::CallbackFailure;
use native_trace_client::{self as trace, TAG_ACTIVITY_MANAGER as TAG};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering::{Relaxed, SeqCst}};

static NEXT_ANR_RECORD_PLACED_ON_QUEUE_COOKIE: AtomicI32 = AtomicI32::new(0);
const EARLY_UNKNOWN: i32 = 1;
const EARLY_SUCCEEDED: i32 = 2;
const EARLY_FAILED_TO_CREATE_FILE: i32 = 3;
const EARLY_TIMED_OUT: i32 = 4;

/// Original per-timeout ANR timing/trace state. Arc cloning by the original callers shares
/// this instance; dropping it neither closes the tracker nor synthesizes an atom/trace event.
#[derive(Debug)]
pub struct AnrLatencyTracker {
    anr_trigger_uptime: AtomicI64,
    end_uptime: AtomicI64,
    app_not_responding_start_uptime: AtomicI64,
    anr_record_placed_on_queue_uptime: AtomicI64,
    anr_processing_started_uptime: AtomicI64,
    dump_stack_traces_start_uptime: AtomicI64,
    update_cpu_stats_now_last_call_uptime: AtomicI64,
    update_cpu_stats_now_total_latency: AtomicI64,
    current_psi_state_last_call_uptime: AtomicI64,
    current_psi_state_total_latency: AtomicI64,
    process_cpu_tracker_methods_last_call_uptime: AtomicI64,
    process_cpu_tracker_methods_total_latency: AtomicI64,
    critical_event_log_last_call_uptime: AtomicI64,
    critical_event_log_total_latency: AtomicI64,
    global_lock_last_try_acquire_start: AtomicI64,
    global_lock_total_contention: AtomicI64,
    pid_lock_last_try_acquire_start: AtomicI64,
    pid_lock_total_contention: AtomicI64,
    ams_lock_last_try_acquire_start: AtomicI64,
    ams_lock_total_contention: AtomicI64,
    proc_lock_last_try_acquire_start: AtomicI64,
    proc_lock_total_contention: AtomicI64,
    anr_record_last_try_acquire_start: AtomicI64,
    anr_record_lock_total_contention: AtomicI64,
    copying_first_pid_start_uptime: AtomicI64,
    copying_first_pid_duration: AtomicI64,
    early_dump_request_submission_uptime: AtomicI64,
    early_dump_executor_pid_count: AtomicI64,
    first_pids_dumping_start_uptime: AtomicI64,
    first_pids_dumping_duration: AtomicI64,
    native_pids_dumping_start_uptime: AtomicI64,
    native_pids_dumping_duration: AtomicI64,
    extra_pids_dumping_start_uptime: AtomicI64,
    extra_pids_dumping_duration: AtomicI64,
    pre_dump_if_lock_too_slow_start_uptime: AtomicI64,
    pre_dump_if_lock_too_slow_duration: AtomicI64,
    notify_app_unresponsive_start_uptime: AtomicI64,
    notify_app_unresponsive_duration: AtomicI64,
    notify_window_unresponsive_start_uptime: AtomicI64,
    notify_window_unresponsive_duration: AtomicI64,
    anr_queue_size: AtomicI32,
    anr_type: i32,
    dumped_processes_count: AtomicI32,
    early_dump_status: AtomicI32,
    temp_file_dumping_start_uptime: AtomicI64,
    temp_file_dumping_duration: AtomicI64,
    is_pushed: AtomicBool,
    is_skipped: AtomicBool,
    copying_first_pid_succeeded: AtomicBool,
    anr_record_placed_on_queue_cookie: i32,
}

impl AnrLatencyTracker {
    /// Original constructor: the cookie is incremented during field initialization, and
    /// the already-sampled TimeoutRecord trigger/kind are assigned without resampling time.
    pub fn new(timeout_kind: i32, anr_trigger_uptime: i64) -> Self {
        let cookie = NEXT_ANR_RECORD_PLACED_ON_QUEUE_COOKIE.fetch_add(1, SeqCst).wrapping_add(1);
        Self {
            anr_trigger_uptime: AtomicI64::new(anr_trigger_uptime),
            end_uptime: AtomicI64::new(0),
            app_not_responding_start_uptime: AtomicI64::new(0),
            anr_record_placed_on_queue_uptime: AtomicI64::new(0),
            anr_processing_started_uptime: AtomicI64::new(0),
            dump_stack_traces_start_uptime: AtomicI64::new(0),
            update_cpu_stats_now_last_call_uptime: AtomicI64::new(0),
            update_cpu_stats_now_total_latency: AtomicI64::new(0),
            current_psi_state_last_call_uptime: AtomicI64::new(0),
            current_psi_state_total_latency: AtomicI64::new(0),
            process_cpu_tracker_methods_last_call_uptime: AtomicI64::new(0),
            process_cpu_tracker_methods_total_latency: AtomicI64::new(0),
            critical_event_log_last_call_uptime: AtomicI64::new(0),
            critical_event_log_total_latency: AtomicI64::new(0),
            global_lock_last_try_acquire_start: AtomicI64::new(0),
            global_lock_total_contention: AtomicI64::new(0),
            pid_lock_last_try_acquire_start: AtomicI64::new(0),
            pid_lock_total_contention: AtomicI64::new(0),
            ams_lock_last_try_acquire_start: AtomicI64::new(0),
            ams_lock_total_contention: AtomicI64::new(0),
            proc_lock_last_try_acquire_start: AtomicI64::new(0),
            proc_lock_total_contention: AtomicI64::new(0),
            anr_record_last_try_acquire_start: AtomicI64::new(0),
            anr_record_lock_total_contention: AtomicI64::new(0),
            copying_first_pid_start_uptime: AtomicI64::new(0),
            copying_first_pid_duration: AtomicI64::new(0),
            early_dump_request_submission_uptime: AtomicI64::new(0),
            early_dump_executor_pid_count: AtomicI64::new(0),
            first_pids_dumping_start_uptime: AtomicI64::new(0),
            first_pids_dumping_duration: AtomicI64::new(0),
            native_pids_dumping_start_uptime: AtomicI64::new(0),
            native_pids_dumping_duration: AtomicI64::new(0),
            extra_pids_dumping_start_uptime: AtomicI64::new(0),
            extra_pids_dumping_duration: AtomicI64::new(0),
            pre_dump_if_lock_too_slow_start_uptime: AtomicI64::new(0),
            pre_dump_if_lock_too_slow_duration: AtomicI64::new(0),
            notify_app_unresponsive_start_uptime: AtomicI64::new(0),
            notify_app_unresponsive_duration: AtomicI64::new(0),
            notify_window_unresponsive_start_uptime: AtomicI64::new(0),
            notify_window_unresponsive_duration: AtomicI64::new(0),
            anr_queue_size: AtomicI32::new(0),
            anr_type: timeout_kind_to_anr_type(timeout_kind),
            dumped_processes_count: AtomicI32::new(0),
            early_dump_status: AtomicI32::new(EARLY_UNKNOWN),
            temp_file_dumping_start_uptime: AtomicI64::new(0),
            temp_file_dumping_duration: AtomicI64::new(0),
            is_pushed: AtomicBool::new(false),
            is_skipped: AtomicBool::new(false),
            copying_first_pid_succeeded: AtomicBool::new(false),
            anr_record_placed_on_queue_cookie: cookie,
        }
    }

    /// Original SystemClock.uptimeMillis clock, independently sampled at each original call.
    pub fn get_uptime_millis(&self) -> i64 { native_handler_runtime::uptime_millis() as i64 }

    /// Records AnrHelper entry before its synchronous trace begin.
    pub fn app_not_responding_started(&self) {
        self.app_not_responding_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("AnrHelper#appNotResponding()"));
    }
    /// Ends AnrHelper's trace in the original finally; it does not close the tracker.
    pub fn app_not_responding_ended(&self) { trace::trace_end(TAG); }

    /// Samples the early-dump submission time and then its current in-flight PID count.
    pub fn early_dump_request_submitted_with_size(&self, current_processed_pid_count: i32) {
        self.early_dump_request_submission_uptime.store(self.get_uptime_millis(), Relaxed);
        self.early_dump_executor_pid_count.store(i64::from(current_processed_pid_count), Relaxed);
    }
    /// Records queue insertion and its async cookie, then emits the original size+1 counter.
    pub fn anr_record_placing_on_queue_with_size(&self, queue_size: i32) {
        self.anr_record_placed_on_queue_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::async_trace_begin(TAG, Some("anrRecordPlacedOnQueue"), self.anr_record_placed_on_queue_cookie);
        self.anr_queue_size.store(queue_size, Relaxed);
        trace::trace_counter(TAG, Some("anrRecordsQueueSize"), i64::from(queue_size.wrapping_add(1)));
    }
    /// Records ProcessErrorStateRecord entry, ending the queue async event before processing begins.
    pub fn anr_processing_started(&self) {
        self.anr_processing_started_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::async_trace_end(TAG, Some("anrRecordPlacedOnQueue"), self.anr_record_placed_on_queue_cookie);
        trace::trace_begin(TAG, Some("anrProcessing"));
    }
    /// Original consumer finally: trace end precedes the explicit idempotent close.
    pub fn anr_processing_ended(&self) { trace::trace_end(TAG); self.close(); }
    /// Records the dump helper entry and begins its trace.
    pub fn dump_stack_traces_started(&self) {
        self.dump_stack_traces_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("dumpStackTraces()"));
    }
    /// Original dump helper finally, also called after a skipped file-creation failure.
    pub fn dump_stack_traces_ended(&self) { trace::trace_end(TAG); }

    /// Original updateCpuStatsNow() start: sample/store uptime before Trace.traceBegin.
    pub fn update_cpu_stats_now_called(&self) {
        self.update_cpu_stats_now_last_call_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("updateCpuStatsNow()"));
    }
    /// Original updateCpuStatsNow() end: accumulate duration before Trace.traceEnd.
    pub fn update_cpu_stats_now_returned(&self) {
        let previous = self.update_cpu_stats_now_total_latency.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.update_cpu_stats_now_last_call_uptime.load(Relaxed));
        self.update_cpu_stats_now_total_latency.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original currentPsiState() start: sample/store uptime before Trace.traceBegin.
    pub fn current_psi_state_called(&self) {
        self.current_psi_state_last_call_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("currentPsiState()"));
    }
    /// Original currentPsiState() end: accumulate duration before Trace.traceEnd.
    pub fn current_psi_state_returned(&self) {
        let previous = self.current_psi_state_total_latency.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.current_psi_state_last_call_uptime.load(Relaxed));
        self.current_psi_state_total_latency.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original processCpuTracker start: sample/store uptime before Trace.traceBegin.
    pub fn process_cpu_tracker_methods_called(&self) {
        self.process_cpu_tracker_methods_last_call_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("processCpuTracker"));
    }
    /// Original processCpuTracker end: accumulate duration before Trace.traceEnd.
    pub fn process_cpu_tracker_methods_returned(&self) {
        let previous = self.process_cpu_tracker_methods_total_latency.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.process_cpu_tracker_methods_last_call_uptime.load(Relaxed));
        self.process_cpu_tracker_methods_total_latency.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original criticalEventLog start: sample/store uptime before Trace.traceBegin.
    pub fn critical_event_log_started(&self) {
        self.critical_event_log_last_call_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("criticalEventLog"));
    }
    /// Original criticalEventLog end: accumulate duration before Trace.traceEnd.
    pub fn critical_event_log_ended(&self) {
        let previous = self.critical_event_log_total_latency.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.critical_event_log_last_call_uptime.load(Relaxed));
        self.critical_event_log_total_latency.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original dumpingFirstPids start: sample/store uptime before Trace.traceBegin.
    pub fn dumping_first_pids_started(&self) {
        self.first_pids_dumping_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("dumpingFirstPids"));
    }
    /// Original dumpingFirstPids end: assign duration before Trace.traceEnd.
    pub fn dumping_first_pids_ended(&self) {
        let duration = self.get_uptime_millis().wrapping_sub(self.first_pids_dumping_start_uptime.load(Relaxed));
        self.first_pids_dumping_duration.store(duration, Relaxed);
        trace::trace_end(TAG);
    }

    /// Original dumpingNativePids start: sample/store uptime before Trace.traceBegin.
    pub fn dumping_native_pids_started(&self) {
        self.native_pids_dumping_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("dumpingNativePids"));
    }
    /// Original dumpingNativePids end: assign duration before Trace.traceEnd.
    pub fn dumping_native_pids_ended(&self) {
        let duration = self.get_uptime_millis().wrapping_sub(self.native_pids_dumping_start_uptime.load(Relaxed));
        self.native_pids_dumping_duration.store(duration, Relaxed);
        trace::trace_end(TAG);
    }

    /// Original dumpingExtraPids start: sample/store uptime before Trace.traceBegin.
    pub fn dumping_extra_pids_started(&self) {
        self.extra_pids_dumping_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("dumpingExtraPids"));
    }
    /// Original dumpingExtraPids end: assign duration before Trace.traceEnd.
    pub fn dumping_extra_pids_ended(&self) {
        let duration = self.get_uptime_millis().wrapping_sub(self.extra_pids_dumping_start_uptime.load(Relaxed));
        self.extra_pids_dumping_duration.store(duration, Relaxed);
        trace::trace_end(TAG);
    }

    /// Original globalLock start: sample/store uptime before Trace.traceBegin.
    pub fn waiting_on_global_lock_started(&self) {
        self.global_lock_last_try_acquire_start.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("globalLock"));
    }
    /// Original globalLock end: accumulate duration before Trace.traceEnd.
    pub fn waiting_on_global_lock_ended(&self) {
        let previous = self.global_lock_total_contention.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.global_lock_last_try_acquire_start.load(Relaxed));
        self.global_lock_total_contention.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original pidLockContention start: sample/store uptime before Trace.traceBegin.
    pub fn waiting_on_pid_lock_started(&self) {
        self.pid_lock_last_try_acquire_start.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("pidLockContention"));
    }
    /// Original pidLockContention end: accumulate duration before Trace.traceEnd.
    pub fn waiting_on_pid_lock_ended(&self) {
        let previous = self.pid_lock_total_contention.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.pid_lock_last_try_acquire_start.load(Relaxed));
        self.pid_lock_total_contention.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original AMSLockContention start: sample/store uptime before Trace.traceBegin.
    pub fn waiting_on_ams_lock_started(&self) {
        self.ams_lock_last_try_acquire_start.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("AMSLockContention"));
    }
    /// Original AMSLockContention end: accumulate duration before Trace.traceEnd.
    pub fn waiting_on_ams_lock_ended(&self) {
        let previous = self.ams_lock_total_contention.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.ams_lock_last_try_acquire_start.load(Relaxed));
        self.ams_lock_total_contention.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original procLockContention start: sample/store uptime before Trace.traceBegin.
    pub fn waiting_on_proc_lock_started(&self) {
        self.proc_lock_last_try_acquire_start.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("procLockContention"));
    }
    /// Original procLockContention end: accumulate duration before Trace.traceEnd.
    pub fn waiting_on_proc_lock_ended(&self) {
        let previous = self.proc_lock_total_contention.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.proc_lock_last_try_acquire_start.load(Relaxed));
        self.proc_lock_total_contention.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original anrRecordLockContention start: sample/store uptime before Trace.traceBegin.
    pub fn waiting_on_anr_record_lock_started(&self) {
        self.anr_record_last_try_acquire_start.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("anrRecordLockContention"));
    }
    /// Original anrRecordLockContention end: accumulate duration before Trace.traceEnd.
    pub fn waiting_on_anr_record_lock_ended(&self) {
        let previous = self.anr_record_lock_total_contention.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.anr_record_last_try_acquire_start.load(Relaxed));
        self.anr_record_lock_total_contention.store(previous.wrapping_add(duration), Relaxed);
        trace::trace_end(TAG);
    }

    /// Original notifyAppUnresponsive() start: sample/store uptime before Trace.traceBegin.
    pub fn notify_app_unresponsive_started(&self) {
        self.notify_app_unresponsive_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("notifyAppUnresponsive()"));
    }
    /// Original notifyAppUnresponsive() end: assign duration before Trace.traceEnd.
    pub fn notify_app_unresponsive_ended(&self) {
        let duration = self.get_uptime_millis().wrapping_sub(self.notify_app_unresponsive_start_uptime.load(Relaxed));
        self.notify_app_unresponsive_duration.store(duration, Relaxed);
        trace::trace_end(TAG);
    }

    /// Original notifyWindowUnresponsive() start: sample/store uptime before Trace.traceBegin.
    pub fn notify_window_unresponsive_started(&self) {
        self.notify_window_unresponsive_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("notifyWindowUnresponsive()"));
    }
    /// Original notifyWindowUnresponsive() end: assign duration before Trace.traceEnd.
    pub fn notify_window_unresponsive_ended(&self) {
        let duration = self.get_uptime_millis().wrapping_sub(self.notify_window_unresponsive_start_uptime.load(Relaxed));
        self.notify_window_unresponsive_duration.store(duration, Relaxed);
        trace::trace_end(TAG);
    }

    /// Begins the native-PID collection trace without introducing a second timing field.
    pub fn native_pid_collection_started(&self) { trace::trace_begin(TAG, Some("nativePidCollection")); }
    /// Ends the native-PID collection trace.
    pub fn native_pid_collection_ended(&self) { trace::trace_end(TAG); }
    /// Begins the original PID-labelled trace; its finite decimal label needs no heap owner.
    pub fn dumping_pid_started(&self, pid: i32) {
        let mut buffer = [0u8; 32];
        let mut rest = &mut buffer[..];
        // A signed i32 has at most11 decimal bytes; prefix11+11 fits the fixed buffer.
        std::io::Write::write_fmt(&mut rest, format_args!("dumpingPid#{}", pid))
            .expect("fixed PID trace label capacity");
        let length = 32 - rest.len();
        let label = std::str::from_utf8(&buffer[..length]).expect("ASCII PID trace label");
        trace::trace_begin(TAG, Some(label));
    }
    /// Counts this completed dump attempt atomically before ending its trace.
    pub fn dumping_pid_ended(&self) {
        self.dumped_processes_count.fetch_add(1, SeqCst);
        trace::trace_end(TAG);
    }
    /// Records the original first-PID copy start and trace.
    pub fn copying_first_pid_started(&self) {
        self.copying_first_pid_start_uptime.store(self.get_uptime_millis(), Relaxed);
        trace::trace_begin(TAG, Some("copyingFirstPid"));
    }
    /// Records copy duration and the actual copy result before ending the trace.
    pub fn copying_first_pid_ended(&self, copy_succeeded: bool) {
        self.copying_first_pid_duration.store(self.get_uptime_millis()
            .wrapping_sub(self.copying_first_pid_start_uptime.load(Relaxed)), Relaxed);
        self.copying_first_pid_succeeded.store(copy_succeeded, Relaxed);
        trace::trace_end(TAG);
    }
    /// Original predump thread volatile start publication, before trace begin.
    pub fn dump_stack_traces_temp_file_started(&self) {
        self.temp_file_dumping_start_uptime.store(self.get_uptime_millis(), SeqCst);
        trace::trace_begin(TAG, Some("dumpStackTracesTempFile"));
    }
    /// Publishes predump duration, then conditionally changes UNKNOWN to SUCCEEDED.
    /// This is the original volatile read/conditional write, not a compare-exchange.
    pub fn dump_stack_traces_temp_file_ended(&self) {
        self.temp_file_dumping_duration.store(self.get_uptime_millis()
            .wrapping_sub(self.temp_file_dumping_start_uptime.load(SeqCst)), SeqCst);
        if self.early_dump_status.load(SeqCst) == EARLY_UNKNOWN {
            self.early_dump_status.store(EARLY_SUCCEEDED, SeqCst);
        }
        trace::trace_end(TAG);
    }
    /// Records the original file-creation failure before its instant trace.
    pub fn dump_stack_traces_temp_file_creation_failed(&self) {
        self.early_dump_status.store(EARLY_FAILED_TO_CREATE_FILE, SeqCst);
        trace::instant(TAG, Some("dumpStackTracesTempFileCreationFailed"));
    }
    /// Records the original timeout before its instant trace.
    pub fn dump_stack_traces_temp_file_timed_out(&self) {
        self.early_dump_status.store(EARLY_TIMED_OUT, SeqCst);
        trace::instant(TAG, Some("dumpStackTracesTempFileTimedOut"));
    }
    /// Emits the queue's size after the record is removed, without changing the push size.
    pub fn anr_records_queue_size_when_popped(&self, queue_size: i32) {
        trace::trace_counter(TAG, Some("anrRecordsQueueSize"), i64::from(queue_size));
    }
    /// Samples the original preDumpIfLockTooSlow start, which has no trace event.
    pub fn pre_dump_if_lock_too_slow_started(&self) {
        self.pre_dump_if_lock_too_slow_start_uptime.store(self.get_uptime_millis(), Relaxed);
    }
    /// Accumulates preDumpIfLockTooSlow duration, which has no trace event.
    pub fn pre_dump_if_lock_too_slow_ended(&self) {
        let previous = self.pre_dump_if_lock_too_slow_duration.load(Relaxed);
        let duration = self.get_uptime_millis().wrapping_sub(self.pre_dump_if_lock_too_slow_start_uptime.load(Relaxed));
        self.pre_dump_if_lock_too_slow_duration.store(previous.wrapping_add(duration), Relaxed);
    }
    /// Original ProcessErrorStateRecord skip marker; it prevents the later close atom.
    pub fn anr_skipped_process_error_state_record_app_not_responding(&self) {
        trace::instant(TAG, Some("AnrSkipped@appNotResponding"));
        self.is_skipped.store(true, Relaxed);
    }
    /// Original dump-file failure skip marker; it prevents the later close atom.
    pub fn anr_skipped_dump_stack_traces(&self) {
        trace::instant(TAG, Some("AnrSkipped@dumpStackTraces"));
        self.is_skipped.store(true, Relaxed);
    }

    /// Original DurationsV5 CSV, including negative/unset timings and the trailing two newlines.
    /// Only output allocation can fail; the same original CF reaches the report writer.
    pub fn dump_as_comma_separated_array_with_header(&self) -> Result<String, CallbackFailure> {
        let mut output = String::new();
        // 25 signed values need at most20 bytes each, plus separators/header/newlines.
        output.try_reserve_exact("DurationsV5: ".len() + 25 * 21 + 2)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        // anr_trigger_uptime
        write!(output, "DurationsV5: {}", self.anr_trigger_uptime.load(Relaxed)).expect("reserved CSV capacity");
        // trigger_to_app
        write!(output, ",{}", self.app_not_responding_start_uptime.load(Relaxed).wrapping_sub(self.anr_trigger_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // app_to_queue
        write!(output, ",{}", self.anr_record_placed_on_queue_uptime.load(Relaxed).wrapping_sub(self.app_not_responding_start_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // queue_to_processing
        write!(output, ",{}", self.anr_processing_started_uptime.load(Relaxed).wrapping_sub(self.anr_record_placed_on_queue_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // processing_to_dump
        write!(output, ",{}", self.dump_stack_traces_start_uptime.load(Relaxed).wrapping_sub(self.anr_processing_started_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // update_cpu_stats_now_total_latency
        write!(output, ",{}", self.update_cpu_stats_now_total_latency.load(Relaxed)).expect("reserved CSV capacity");
        // current_psi_state_total_latency
        write!(output, ",{}", self.current_psi_state_total_latency.load(Relaxed)).expect("reserved CSV capacity");
        // process_cpu_tracker_methods_total_latency
        write!(output, ",{}", self.process_cpu_tracker_methods_total_latency.load(Relaxed)).expect("reserved CSV capacity");
        // critical_event_log_total_latency
        write!(output, ",{}", self.critical_event_log_total_latency.load(Relaxed)).expect("reserved CSV capacity");
        // global_lock_total_contention
        write!(output, ",{}", self.global_lock_total_contention.load(Relaxed)).expect("reserved CSV capacity");
        // pid_lock_total_contention
        write!(output, ",{}", self.pid_lock_total_contention.load(Relaxed)).expect("reserved CSV capacity");
        // ams_lock_total_contention
        write!(output, ",{}", self.ams_lock_total_contention.load(Relaxed)).expect("reserved CSV capacity");
        // proc_lock_total_contention
        write!(output, ",{}", self.proc_lock_total_contention.load(Relaxed)).expect("reserved CSV capacity");
        // anr_record_lock_total_contention
        write!(output, ",{}", self.anr_record_lock_total_contention.load(Relaxed)).expect("reserved CSV capacity");
        // anr_queue_size
        write!(output, ",{}", self.anr_queue_size.load(Relaxed)).expect("reserved CSV capacity");
        // dump_stack_traces_io_time
        write!(output, ",{}", (if self.first_pids_dumping_start_uptime.load(Relaxed) > 0 { self.first_pids_dumping_start_uptime.load(Relaxed) } else { self.copying_first_pid_start_uptime.load(Relaxed) }).wrapping_sub(self.dump_stack_traces_start_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // temp_file_dumping_duration
        write!(output, ",{}", self.temp_file_dumping_duration.load(SeqCst)).expect("reserved CSV capacity");
        // temp_dump_queue_duration
        write!(output, ",{}", self.temp_file_dumping_start_uptime.load(SeqCst).wrapping_sub(self.early_dump_request_submission_uptime.load(Relaxed))).expect("reserved CSV capacity");
        // early_dump_executor_pid_count
        write!(output, ",{}", self.early_dump_executor_pid_count.load(Relaxed)).expect("reserved CSV capacity");
        // copying_first_pid_duration
        write!(output, ",{}", self.copying_first_pid_duration.load(Relaxed)).expect("reserved CSV capacity");
        // early_dump_status
        write!(output, ",{}", self.early_dump_status.load(SeqCst)).expect("reserved CSV capacity");
        // copying_first_pid_succeeded
        write!(output, ",{}", i32::from(self.copying_first_pid_succeeded.load(Relaxed))).expect("reserved CSV capacity");
        // pre_dump_if_lock_too_slow_duration
        write!(output, ",{}", self.pre_dump_if_lock_too_slow_duration.load(Relaxed)).expect("reserved CSV capacity");
        // notify_app_unresponsive_duration
        write!(output, ",{}", self.notify_app_unresponsive_duration.load(Relaxed)).expect("reserved CSV capacity");
        // notify_window_unresponsive_duration
        write!(output, ",{}", self.notify_window_unresponsive_duration.load(Relaxed)).expect("reserved CSV capacity");
        output.push_str("\n\n");
        Ok(output)
    }

    /// Original explicit close: skipped or already-pushed trackers do nothing. StatsLog is
    /// called before the pushed flag changes; there is no destructor fallback or new lock.
    pub fn close(&self) {
        if !self.is_skipped.load(Relaxed) && !self.is_pushed.load(Relaxed) {
            self.end_uptime.store(self.get_uptime_millis(), Relaxed);
            self.push_atom();
            self.is_pushed.store(true, Relaxed);
        }
    }

    /// Writes exactly the original atom fields; public for the original testing contract.
    /// This does not update the pushed flag; only explicit close does so.
    pub fn push_atom(&self) {
        let value = AnrLatencyReported {
            total_duration: self.end_uptime.load(Relaxed).wrapping_sub(self.anr_trigger_uptime.load(Relaxed)),
            triggering_to_stack_dump_duration: self.first_pids_dumping_start_uptime.load(Relaxed).wrapping_sub(self.anr_trigger_uptime.load(Relaxed)),
            triggering_to_app_not_responding_duration: self.app_not_responding_start_uptime.load(Relaxed).wrapping_sub(self.anr_trigger_uptime.load(Relaxed)),
            app_not_responding_duration: self.anr_record_placed_on_queue_uptime.load(Relaxed).wrapping_sub(self.app_not_responding_start_uptime.load(Relaxed)),
            anr_record_placed_on_queue_duration: self.anr_processing_started_uptime.load(Relaxed).wrapping_sub(self.anr_record_placed_on_queue_uptime.load(Relaxed)),
            anr_processing_duration: self.dump_stack_traces_start_uptime.load(Relaxed).wrapping_sub(self.anr_processing_started_uptime.load(Relaxed)),
            dump_stack_traces_duration: self.first_pids_dumping_duration.load(Relaxed).wrapping_add(self.native_pids_dumping_duration.load(Relaxed)).wrapping_add(self.extra_pids_dumping_duration.load(Relaxed)),
            update_cpu_stats_now_total_duration: self.update_cpu_stats_now_total_latency.load(Relaxed),
            current_psi_state_total_duration: self.current_psi_state_total_latency.load(Relaxed),
            process_cpu_tracker_methods_total_duration: self.process_cpu_tracker_methods_total_latency.load(Relaxed),
            critical_event_log_duration: self.critical_event_log_total_latency.load(Relaxed),
            global_lock_total_contention: self.global_lock_total_contention.load(Relaxed),
            pid_lock_total_contention: self.pid_lock_total_contention.load(Relaxed),
            ams_lock_total_contention: self.ams_lock_total_contention.load(Relaxed),
            proc_lock_total_contention: self.proc_lock_total_contention.load(Relaxed),
            anr_record_lock_total_contention: self.anr_record_lock_total_contention.load(Relaxed),
            anr_queue_size_when_pushed: self.anr_queue_size.load(Relaxed),
            anr_type: self.anr_type,
            dumped_processes_count: self.dumped_processes_count.load(SeqCst),
        };
        anr_latency_reported(&value);
    }
}

// Original enum translation; APP_REGISTERED/JOB_SERVICE and unknown kinds map to UNKNOWN.
fn timeout_kind_to_anr_type(timeout_kind: i32) -> i32 {
    match timeout_kind {
        1 => 4, 2 => 5, 3 => 1, 4 => 3, 5 => 2, 6 => 6, 8 => 7, _ => 0,
    }
}
