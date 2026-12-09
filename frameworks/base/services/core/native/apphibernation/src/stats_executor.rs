// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService's one background executor as StatsManager's pull executor. It is the
//! same `Executors.newSingleThreadScheduledExecutor` identity used by disk writes and phase
//! 1000 global restore; StatsManager never creates a provider-specific worker or queue.

use native_framework::native_stats_manager::{PullAtomWork, ScheduleOutcome, StatsPullExecutor};
#[cfg(not(native_services_image))]
use native_framework::native_stats_manager::Completion;
use super::executor::ScheduledPool;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::Runnable;
#[cfg(not(native_services_image))]
use std::ffi::c_void;
use std::sync::Arc;

pub(in crate::native_app_hibernation_service) struct AppHibernationPullExecutor {
    pool: ScheduledPool,
}

impl AppHibernationPullExecutor {
    pub fn new(pool: ScheduledPool) -> Arc<Self> { Arc::new(Self { pool }) }
}

impl StatsPullExecutor for AppHibernationPullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        #[cfg(native_services_image)]
        let result = {
            let work = std::sync::Mutex::new(Some(work));
            self.pool.schedule_runnable(move || {
                let work = work.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
                    .expect("single StatsManager pull Runnable invocation");
                work.run()
            }, 0).map(drop)
        };
        #[cfg(not(native_services_image))]
        let result = {
            unsafe extern "C" fn invoke(context: *mut c_void, _thread: *const c_void) -> Completion {
                (*context.cast::<Option<PullAtomWork>>()).take()
                    .expect("single StatsManager pull Runnable invocation").run()
            }
            unsafe extern "C" fn release(context: *mut c_void) {
                drop(Box::from_raw(context.cast::<Option<PullAtomWork>>()));
            }
            let runnable = Runnable { context: Box::into_raw(Box::new(Some(work))).cast(),
                invoke, release };
            unsafe { self.pool.execute(runnable) }
        };
        match result {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(error) if error.is_rejected() => ScheduleOutcome::Rejected,
            Err(error) => ScheduleOutcome::Thrown(error.into_uncaught()
                .expect("non-rejection ScheduledPool failure retains original Throwable")),
        }
    }
}
