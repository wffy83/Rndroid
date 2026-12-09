// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BpfNetMaps.setPullAtomCallback: same pinned maps, Context StatsManager and BackgroundThread.

use crate::bpf::BpfNetMaps;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use native_stats_event_sdk::Builder;
use native_stats_manager_client::{PullAtomWork, ScheduleOutcome, StatsEvent,
    StatsPullAtomCallback, StatsPullExecutor};
use std::ffi::c_void;
use std::sync::Arc;

const NETWORK_BPF_MAP_INFO: i32 = 10161;
const PULL_SUCCESS: i32 = 0;
const PULL_SKIP: i32 = 1;

pub(crate) fn register(context: &NativeApplicationContext, maps: Arc<BpfNetMaps>)
    -> Result<(), CallbackFailure> {
    let stats = context.stats_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
    let executor = native_framework::ConnectivityBackgroundThread::executor()?
        .ok_or_else(native_context_sdk::null_pointer_failure)?;
    stats.set_pull_atom_callback_queued(NETWORK_BPF_MAP_INFO, None,
        Arc::new(PullExecutor(executor)), Arc::new(PullCallback(maps)))
        .map_err(native_context_sdk::Error::into_callback_failure)
}

struct PullCallback(Arc<BpfNetMaps>);
impl StatsPullAtomCallback for PullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        if atom != NETWORK_BPF_MAP_INFO {
            native_log_output::error(native_log_output::MAIN, "BpfNetMaps",
                &format!("Unexpected atom tag: {atom}"));
            return Ok(PULL_SKIP);
        }
        let (cookie, owner, permission) = match self.0.map_info_counts() {
            Ok(counts) => counts,
            Err(error) => {
                native_log_output::error(native_log_output::MAIN, "BpfNetMaps",
                    &format!("Failed to pull NETWORK_BPF_MAP_INFO atom: {error}"));
                return Ok(PULL_SKIP);
            }
        };
        let mut event = Builder::new();
        event.set_atom_id(atom);
        event.write_int(cookie).write_int(owner).write_int(permission);
        events.push(event.build());
        Ok(PULL_SUCCESS)
    }
}

struct PullExecutor(HandlerExecutor);
impl StatsPullExecutor for PullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        match self.0.execute_fallible_classified("android.os.Handler", move || {
            let result = work.run();
            if result.is_normal() { Ok(()) }
            else { Err(unsafe { CallbackFailure::from_uncaught(result.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(HandlerError::QueueClosed) => ScheduleOutcome::Rejected,
            Err(error) => ScheduleOutcome::Thrown(scheduler_failure(error)),
        }
    }
}

struct SchedulerFailure { _cause: HandlerError, description: String }
fn scheduler_failure(error: HandlerError) -> native_thread_abi::UncaughtFailure {
    if let HandlerError::CallbackFailed(failure) = &error {
        if let Some(original) = failure.uncaught() { return original; }
    }
    unsafe extern "C" fn describe(pointer: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let text = &(*pointer.cast::<SchedulerFailure>()).description;
        emit(output, text.as_ptr(), text.len());
    }
    unsafe extern "C" fn release(pointer: *mut c_void) {
        drop(Box::from_raw(pointer.cast::<SchedulerFailure>()));
    }
    let description = error.to_string();
    let mut result = native_thread_abi::UncaughtFailure::success();
    result.error = native_thread_abi::Failure {
        payload: Box::into_raw(Box::new(SchedulerFailure { _cause: error, description })).cast(),
        destroy: Some(release), describe: Some(describe),
    };
    result
}
