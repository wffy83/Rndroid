// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsService.initializeRarelyUsedPackagesList through its original Context/Manager.
use native_framework::native_appops_framework_client::{HistoricalExecutor, HistoricalRequest};
use crate::native_appops_runtime::{AppOpsOperationClock, AppOpsRarelyUsedPackages,
    AppOpsRarelyUsedPackagesInitializer, SystemAppOpsOperationClock,
    HISTORY_FLAG_AGGREGATE, OP_FLAG_SELF, OP_FLAG_TRUSTED_PROXIED};
use native_framework::native_async_task_executor::{AsyncTaskExecutor, BackgroundException};
use native_framework::native_service_context_client::ServiceContext;
use std::{collections::BTreeSet, sync::{Arc, Mutex}};

pub(super) struct AppOpsHistoricalRarelyUsedPackagesInitializer {
    context: ServiceContext,
    executor: Arc<AsyncTaskExecutor>,
    clock: SystemAppOpsOperationClock,
}
impl AppOpsHistoricalRarelyUsedPackagesInitializer {
    pub(super) fn new(context: ServiceContext, executor: Arc<AsyncTaskExecutor>) -> Self {
        Self { context, executor, clock: SystemAppOpsOperationClock::new() }
    }
}
impl AppOpsRarelyUsedPackagesInitializer for AppOpsHistoricalRarelyUsedPackagesInitializer {
    fn initialize_rarely_used_packages(&self, candidates: Vec<String>,
        runtime_app_ops: Box<dyn FnOnce() -> Result<Vec<u32>, String> + Send>,
        completion: Box<dyn Fn(AppOpsRarelyUsedPackages) + Send + Sync>) -> Result<(), String> {
        // Select and retain this Context's actual Manager BEFORE evaluating shouldCollectNotes.
        // A nullable receiver does not skip the following argument construction.
        let manager = self.context.app_ops().map_err(|error| error.to_string())?;
        let op_codes = runtime_app_ops()?.into_iter().map(|code| code as i32).collect();
        let request = HistoricalRequest {
            beginTimeMillis: self.clock.wall_time_millis().saturating_sub(7 * 24 * 60 * 60 * 1_000).max(0),
            endTimeMillis: i64::MAX,
            historyFlags: HISTORY_FLAG_AGGREGATE as i32,
            uid: -1,
            filterByOpCodes: true,
            opCodes: Some(op_codes),
            flags: (OP_FLAG_SELF | OP_FLAG_TRUSTED_PROXIED) as i32,
            ..Default::default()
        };
        let candidates: AppOpsRarelyUsedPackages = Arc::new(Mutex::new(candidates.into_iter().collect()));
        let completion: Arc<dyn Fn(AppOpsRarelyUsedPackages) + Send + Sync> = completion.into();
        let executor = self.executor.clone();
        let delivery = HistoricalExecutor::new(move |result| {
            let candidates = candidates.clone();
            let completion = completion.clone();
            executor.execute_fallible(move || {
                // AppOpsManager submits the nullable value unchanged. Dereferencing it is
                // Consumer.accept work, after identity restoration on the submitting thread.
                let Some(result) = result else {
                    return native_framework::native_binder_death::proxy::into_uncaught_exception(
                        crate::native_appops_runtime::historical_consumer_null_pointer())
                        .expect("AppOps producer supplies original Throwable operations");
                };
                let used = result.aggregateEntries.iter().map(|entry| entry.packageName.as_str())
                    .collect::<BTreeSet<_>>();
                candidates.lock().unwrap_or_else(|p| p.into_inner())
                    .retain(|package| !used.contains(package.as_str()));
                // Reusable Consumer and the SAME candidates set, including later service
                // additions/removals after the field is assigned on the first callback.
                completion(candidates);
                BackgroundException::success()
            }).map_err(|error| super::illegal_state(error.to_string()))
        });
        manager.ok_or_else(|| "Context AppOpsManager is null".to_owned())?
            .get_historical_ops(&request, &delivery).map_err(|error| error.to_string())
    }
}
