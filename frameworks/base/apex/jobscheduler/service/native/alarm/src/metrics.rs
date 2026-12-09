// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MetricsHelper: construction has no StatsManager lookup or callback registration.
//! Pull callbacks retain the original Context, service monitor and shared BackgroundThread.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use native_framework::native_stats_manager::{PullAtomWork, ScheduleOutcome, StatsPullAtomCallback, StatsPullExecutor};

use crate::native_alarm::{Alarm, AlarmType, ExactAllowReason, FLAG_ALLOW_WHILE_IDLE};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct MetricsHelper {
    context: native_framework::native_activity_thread_runtime::NativeApplicationContext,
    _lock: Arc<parking_lot::ReentrantMutex<()>>,
}
impl MetricsHelper {
    pub fn new(context: native_framework::native_activity_thread_runtime::NativeApplicationContext,
        lock: Arc<parking_lot::ReentrantMutex<()>>) -> Self {
        Self { context, _lock: lock }
    }
    pub(crate) fn register_puller(&self, owner: Arc<crate::native_alarm::NativeAlarmManagerService>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let stats = self.context.stats_manager()?;
        #[cfg(target_os = "android")]
        use native_framework::native_background_thread;
        let executor = native_background_thread::BackgroundThread::process_shared()?.executor();
        stats.set_pull_atom_callback_queued(10106, None, Arc::new(PullExecutor(executor)),
            Arc::new(PullCallback(owner)))?;
        Ok(())
    }
}

struct PullCallback(Arc<crate::native_alarm::NativeAlarmManagerService>);
impl StatsPullAtomCallback for PullCallback {
    fn on_pull_atom(&self, atom: i32, data: &mut Vec<StatsEvent>)
        -> binder::Result<i32> {
        if atom != 10106 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some(format!("Unknown tag{atom}"))));
        }
        let now = native_system_clock_client::elapsed_realtime();
        let counts = self.0.pending_alarm_metrics(now).map_err(crate::native_alarm::alarm_status)?;
        let mut event = Builder::new_builder();
        event.set_atom_id(atom);
        for value in counts { event.write_int(value); }
        data.push(event.build());
        Ok(0) // StatsManager.PULL_SUCCESS
    }
}

struct PullExecutor(native_handler_runtime::HandlerExecutor);
impl StatsPullExecutor for PullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        match self.0.execute_fallible(move || {
            let completion = work.run();
            if completion.is_normal() { Ok(()) }
            else { Err(unsafe { native_handler_runtime::CallbackFailure::from_uncaught(
                completion.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(native_handler_runtime::HandlerError::QueueClosed) => ScheduleOutcome::Rejected,
            Err(error) => ScheduleOutcome::Thrown(scheduler_failure(error)),
        }
    }
}

struct SchedulerFailure { _cause: native_handler_runtime::HandlerError, description: String }
fn scheduler_failure(error: native_handler_runtime::HandlerError)
    -> native_thread_client::UncaughtFailure {
    if let native_handler_runtime::HandlerError::CallbackFailed(failure) = &error {
        if let Some(original) = failure.uncaught() { return original; }
    }
    // An opaque Native owner failure remains opaque. Keep its real lease; no Java class,
    // stack or Throwable membership is inferred from the diagnostic text.
    let description = error.to_string();
    let payload = Box::into_raw(Box::new(SchedulerFailure { _cause: error, description })).cast();
    let mut result = native_thread_client::UncaughtFailure::success();
    result.error = native_thread_client::Failure {
        payload, describe: Some(describe_scheduler_failure), destroy: Some(release_scheduler_failure),
    };
    result
}
unsafe extern "C" fn describe_scheduler_failure(context: *const std::ffi::c_void,
    output: *mut std::ffi::c_void,
    emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let description = &(*context.cast::<SchedulerFailure>()).description;
    emit(output, description.as_ptr(), description.len());
}
unsafe extern "C" fn release_scheduler_failure(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<SchedulerFailure>()));
}

extern "C" {
    fn native_alarm_log_scheduled(uid: i32, exact: u8, wakeup: u8, allow_while_idle: u8,
        alarm_clock: u8, repeating: u8, reason: i32, rtc: u8, process_state: i32);
    fn native_alarm_log_batch(alarms: i32, wakeups: i32, uids: *const i32, counts: *const i32,
        wakeup_counts: *const i32, size: usize);
}

/// Immutable fields read by pushAlarmScheduled after setImplLocked's effects finish.
pub(crate) struct Scheduled {
    uid: i32, exact: bool, wakeup: bool, allow_while_idle: bool, alarm_clock: bool,
    repeating: bool, reason: i32, rtc: bool,
}
impl Scheduled {
    pub fn capture(alarm: &Alarm) -> Self {
        Self { uid: alarm.uid, exact: alarm.window_length_millis == 0, wakeup: alarm.wakeup,
            allow_while_idle: alarm.flags & FLAG_ALLOW_WHILE_IDLE != 0,
            alarm_clock: alarm.alarm_clock.is_some(), repeating: alarm.repeat_interval_millis != 0,
            reason: match alarm.exact_allow_reason {
                ExactAllowReason::NotApplicable => 0, ExactAllowReason::ScheduleExactPermission => 1,
                ExactAllowReason::PowerAllowlist => 2, ExactAllowReason::Compat => 3,
                ExactAllowReason::UseExactPermission => 4, ExactAllowReason::Listener => 5,
                ExactAllowReason::Prioritized => 6,
            }, rtc: matches!(alarm.alarm_type, AlarmType::Rtc | AlarmType::RtcWakeup) }
    }
    pub fn push(&self, caller_process_state: i32) {
        let state = native_activity_manager_framework_client::process_state_am_to_proto(caller_process_state);
        unsafe { native_alarm_log_scheduled(self.uid, self.exact as u8, self.wakeup as u8,
            self.allow_while_idle as u8, self.alarm_clock as u8, self.repeating as u8,
            self.reason, self.rtc as u8, state); }
    }
}

pub(crate) struct Batch {
    alarms: i32, wakeups: i32, counts: BTreeMap<i32, (i32, i32)>,
}
impl Batch {
    pub fn capture(alarms: &[Alarm], wakeups: i32) -> Self {
        let mut counts = BTreeMap::<i32, (i32, i32)>::new();
        for alarm in alarms {
            let count = counts.entry(alarm.uid).or_default();
            count.0 = count.0.wrapping_add(1);
            if alarm.wakeup { count.1 = count.1.wrapping_add(1); }
        }
        Self { alarms: alarms.len() as i32, wakeups, counts }
    }
    pub fn push(self) {
        // SparseIntArray's signed UID order, including zeros for non-wakeup-only UIDs.
        let mut uids = Vec::new();
        let mut counts = Vec::new();
        let mut wakeup_counts = Vec::new();
        for (uid, (count, wakeups)) in self.counts {
            uids.push(uid); counts.push(count); wakeup_counts.push(wakeups);
        }
        unsafe { native_alarm_log_batch(self.alarms, self.wakeups, uids.as_ptr(), counts.as_ptr(),
            wakeup_counts.as_ptr(), uids.len()); }
    }
}
