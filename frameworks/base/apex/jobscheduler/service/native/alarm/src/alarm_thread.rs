// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AlarmManagerService.AlarmThread: the original named Thread, not a HandlerThread or pool.

#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_alarm::{AlarmError, NativeAlarmManagerService};
use native_thread_client::{ConstructionError, Run, StartResult, Thread, UncaughtFailure};
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};

/// Original construction/start outcome, retaining the shared Thread producer's failure.
pub enum AlarmThreadStartFailure {
    /// Thread's super-constructor failed before the subclass fields were assigned.
    Construction(ConstructionError),
    /// Thread.start failed; no replacement thread or retry was attempted.
    Start(StartResult),
}
impl std::fmt::Debug for AlarmThreadStartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Construction(error) => write!(f, "AlarmThread construction: {error:?}"),
            Self::Start(error) => write!(f, "AlarmThread start: {} ({})", error.code, error.native_error),
        }
    }
}
impl std::fmt::Display for AlarmThreadStartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, f) }
}
impl std::error::Error for AlarmThreadStartFailure {}

// These are fields of the Thread instance, not service-global counters or a per-run reset.
// Atomic scalar access avoids a Rust data race if run() is invoked directly and concurrently;
// separate read/write operations retain the original non-atomic Java increment.
pub(crate) struct Counters { false_wakeups: AtomicI32, wtf_threshold: AtomicI32 }
impl Counters {
    fn new() -> Self { Self { false_wakeups: AtomicI32::new(0), wtf_threshold: AtomicI32::new(100) } }
    pub(crate) fn false_wakeup(&self, now: i64) {
        let count = self.false_wakeups.load(Ordering::Relaxed).wrapping_add(1);
        self.false_wakeups.store(count, Ordering::Relaxed);
        if count >= self.wtf_threshold.load(Ordering::Relaxed) {
            native_log_wtf::wtf(native_log_wtf::SYSTEM, "AlarmManager",
                &format!("Too many ({count}) false wakeups, nowElapsed={now}"), None);
            let threshold = self.wtf_threshold.load(Ordering::Relaxed);
            if threshold < 100_000 { self.wtf_threshold.store(threshold.wrapping_mul(10), Ordering::Relaxed); }
            else { self.false_wakeups.store(0, Ordering::Relaxed); }
        }
    }
}

struct Entry {
    owner: Arc<NativeAlarmManagerService>,
    // Only the super-constructor/field-assignment boundary; not a readiness handshake.
    counters: Mutex<Option<Arc<Counters>>>,
}
unsafe extern "C" fn run(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let entry = &*context.cast::<Entry>();
    let counters = entry.counters.lock().expect("AlarmThread fields")
        .as_ref().expect("AlarmThread constructed").clone();
    match entry.owner.run_alarm_thread(&counters) {
        Ok(()) => UncaughtFailure::success(),
        Err(error) => {
            let original = match &error {
                AlarmError::Receiver(status) | AlarmError::Power(status) | AlarmError::Framework(status) | AlarmError::Package(status)
                | AlarmError::ActivityManager(status) =>
                    native_framework::native_binder_death::proxy::uncaught_exception(status),
                AlarmError::Broadcast(native_framework::native_activity_thread_runtime::BroadcastSendError::Exception(status)) =>
                    native_framework::native_binder_death::proxy::uncaught_exception(status),
                AlarmError::PendingIntent(native_framework::native_pending_intent_client::PendingIntentClientError::BinderFailure { cause, .. }) =>
                    native_framework::native_binder_death::proxy::uncaught_exception(cause),
                _ => None,
            };
            if let Some(original) = original { return original; }
            // Keep the actual producer payload. Alarm's legacy error variants still do not all
            // supply Throwable readout; do not invent an empty stack or return successful exit.
            UncaughtFailure {
                error: native_thread_client::Failure {
                    payload: Box::into_raw(Box::new(error)).cast(),
                    destroy: Some(release_error), describe: Some(describe_error),
                },
                thread_death: false, print_stack: Some(print_error),
                readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            }
        }
    }
}
unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<Entry>())); }
unsafe extern "C" fn release_error(context: *mut c_void) { drop(Box::from_raw(context.cast::<AlarmError>())); }
unsafe extern "C" fn describe_error(context: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let text = (*context.cast::<AlarmError>()).to_string();
    emit(output, text.as_ptr(), text.len());
}
unsafe extern "C" fn print_error(_: *const c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}

/// Original onStart driver-present branch. Caller holds mLock and has constructed ALL receivers.
/// # Safety
/// Parent Thread construction and process uncaught handlers must be installed, as for AOSP
/// SystemServer. Original shared Thread owns attachment, run, dispatch and eventual peer exit.
pub(crate) unsafe fn start(owner: Arc<NativeAlarmManagerService>) -> Result<(), AlarmThreadStartFailure> {
    if !owner.is_alarm_driver_present() {
        native_log_output::warning_record(native_log_output::SYSTEM, "AlarmManager",
            "Failed to open alarm driver. Falling back to a handler.");
        return Ok(());
    }
    let entry = Box::into_raw(Box::new(Entry { owner, counters: Mutex::new(None) }));
    let thread = match Thread::create_named(&"AlarmManager".to_utf16_vec(), 0,
        Some(Run { context: entry.cast(), invoke: run, release })) {
        Ok(thread) => thread,
        Err(error) => { release(entry.cast()); return Err(AlarmThreadStartFailure::Construction(error)); }
    };
    *(*entry).counters.lock().expect("AlarmThread fields") = Some(Arc::new(Counters::new()));
    let result = thread.start();
    if result.code != 0 { return Err(AlarmThreadStartFailure::Start(result)); }
    // Original waitThread is a local variable. The running shared Thread retains its own body;
    // neither a service-to-Thread cycle nor an extra resident waiter is introduced here.
    Ok(())
}
