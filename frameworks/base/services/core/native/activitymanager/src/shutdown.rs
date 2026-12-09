// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's API-34 clean-shutdown edge for the Power owner.
//!
//! The endpoint reuses the one `BroadcastQueueAuthority`, its AMS main Handler and receiver-death
//! state. It creates no queue, manager or thread. The caller is Power's existing ShutdownThread
//! worker; only the completion callback is posted to the retained UI/main Looper Handler.

#![allow(missing_docs)]

use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastDelivery, BroadcastDeliveryGroupPolicy, BroadcastLocalResultReceiver,
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    FLAG_RECEIVER_FOREGROUND, FLAG_RECEIVER_REGISTERED_ONLY, USER_ALL,
};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::Intent;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
pub const SHUTDOWN_PERMISSION: &str = "android.permission.SHUTDOWN";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityManagerShutdownTimedResult {
    Complete,
    TimedOut,
}

/// D04's process-local `ActivityTaskManagerService.shuttingDown` edge.
pub trait ActivityTaskManagerShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutting_down(&self, booted: bool, timeout_millis: i64) -> Result<bool, String>;
}

/// AMS's live `mBooted` fact; it is not inferred from broadcast readiness.
pub trait ActivityManagerBootStateSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn booted(&self) -> Result<bool, String>;
}

/// D02 AppOps' synchronous two-file/history shutdown boundary.
pub trait ActivityManagerAppOpsShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
}

/// UsageStatsManagerInternal's process-local persistence boundary.
pub trait ActivityManagerUsageStatsShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn prepare_shutdown(&self) -> Result<(), String>;
}

/// BatteryStatsService's existing synchronous shutdown boundary.
pub trait ActivityManagerBatteryStatsShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
}

/// D06 ProcessStatsService's existing synchronous shutdown boundary.
pub trait ActivityManagerProcessStatsShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
}

pub struct ActivityManagerShutdownDependencies {
    pub boot_state: Arc<dyn ActivityManagerBootStateSource>,
    pub activity_task_manager: Arc<dyn ActivityTaskManagerShutdownEndpoint>,
    pub app_ops: Arc<dyn ActivityManagerAppOpsShutdownEndpoint>,
    pub usage_stats: Arc<dyn ActivityManagerUsageStatsShutdownEndpoint>,
    pub battery_stats: Arc<dyn ActivityManagerBatteryStatsShutdownEndpoint>,
    pub process_stats: Arc<dyn ActivityManagerProcessStatsShutdownEndpoint>,
}

struct ActivityManagerShutdownLifecycle {
    boot_state: Arc<dyn ActivityManagerBootStateSource>,
    activity_task_manager: Arc<dyn ActivityTaskManagerShutdownEndpoint>,
    app_ops: Arc<dyn ActivityManagerAppOpsShutdownEndpoint>,
    usage_stats: Arc<dyn ActivityManagerUsageStatsShutdownEndpoint>,
    battery_stats: Arc<dyn ActivityManagerBatteryStatsShutdownEndpoint>,
    process_stats: Arc<dyn ActivityManagerProcessStatsShutdownEndpoint>,
}

/// The sole D03 endpoint consumed by Power's `ShutdownActivityEffects` adapter.
pub struct NativeActivityManagerShutdownEndpoint {
    broadcasts: BroadcastQueueAuthority,
    completion_handler: Handler,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    lifecycle: ActivityManagerShutdownLifecycle,
}

impl NativeActivityManagerShutdownEndpoint {
    /// `completion_handler` is the retained Handler on the Looper from which ShutdownThread was
    /// started. API 34 posts its result receiver there before waking the shutdown worker.
    pub fn new(
        broadcasts: BroadcastQueueAuthority,
        completion_handler: &Handler,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        dependencies: ActivityManagerShutdownDependencies,
    ) -> Arc<Self> {
        Arc::new(Self {
            broadcasts,
            completion_handler: completion_handler.clone(),
            permissions,
            lifecycle: ActivityManagerShutdownLifecycle {
                boot_state: dependencies.boot_state,
                activity_task_manager: dependencies.activity_task_manager,
                app_ops: dependencies.app_ops,
                usage_stats: dependencies.usage_stats,
                battery_stats: dependencies.battery_stats,
                process_stats: dependencies.process_stats,
            },
        })
    }

    /// Power calls this before it enters the permanent `wait=true` wait. No absent owner may be
    /// represented as ready.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.lifecycle.ensure_ready()
    }

    /// Sends API-34's default-modern-queue shutdown broadcast and waits on Power's existing
    /// worker. Despite the historical "ordered broadcast" description, API 34 sets
    /// `serialized=false` when the modern queue is enabled: receiver processes may run in
    /// parallel, while this result callback remains a barrier until every receiver is terminal.
    pub fn broadcast_shutdown(
        &self,
        timeout_millis: i64,
    ) -> Result<ActivityManagerShutdownTimedResult, String> {
        if timeout_millis < 0 {
            return Err(format!(
                "negative shutdown broadcast timeout {timeout_millis} ms"
            ));
        }
        if self.completion_handler.is_current_thread() {
            return Err(
                "shutdown broadcast cannot block its own completion Looper thread".to_owned(),
            );
        }

        let completion = Arc::new(ShutdownBroadcastCompletion::default());
        let callback: Arc<dyn BroadcastLocalResultReceiver> = Arc::new(ShutdownResultReceiver {
            handler: self.completion_handler.clone(), completion: completion.clone(),
        });
        self.broadcasts
            .send_broadcast_from_system_server_with_callback(
                shutdown_broadcast_request(),
                callback,
            )
            .map_err(|error| format!("ACTION_SHUTDOWN enqueue failed: {error}"))?;
        completion.wait(timeout_millis)
    }

    /// Mirrors `ActivityManagerService.shutdown`: permission first, then ATMS, AppOps,
    /// UsageStats, BatteryStats and ProcessStats in exact order. The ATMS timeout result is
    /// returned exactly as the Binder method does; Power intentionally continues either way.
    pub fn shutdown(&self, timeout_millis: i64) -> Result<bool, String> {
        if timeout_millis < 0 {
            return Err(format!(
                "negative ActivityManager timeout {timeout_millis} ms"
            ));
        }
        self.enforce_shutdown_permission()?;
        self.lifecycle.shutdown(timeout_millis)
    }

    fn enforce_shutdown_permission(&self) -> Result<(), String> {
        let transaction = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(transaction.calling_uid()).map_err(|_| {
            format!(
                "ActivityManager shutdown caller UID {} exceeds Android's signed range",
                transaction.calling_uid()
            )
        })?;
        if self.permissions.check_permission(
            Some(SHUTDOWN_PERMISSION),
            transaction.calling_pid(),
            calling_uid,
        )? {
            Ok(())
        } else {
            Err(format!("Requires permission {SHUTDOWN_PERMISSION}"))
        }
    }
}

impl ActivityManagerShutdownLifecycle {
    fn ensure_ready(&self) -> Result<(), String> {
        let mut failures = Vec::new();
        collect_failure(
            "AMS boot state",
            self.boot_state.ensure_ready(),
            &mut failures,
        );
        collect_failure(
            "ActivityTaskManager",
            self.activity_task_manager.ensure_ready(),
            &mut failures,
        );
        collect_failure("AppOps", self.app_ops.ensure_ready(), &mut failures);
        collect_failure("UsageStats", self.usage_stats.ensure_ready(), &mut failures);
        collect_failure(
            "BatteryStats",
            self.battery_stats.ensure_ready(),
            &mut failures,
        );
        collect_failure(
            "ProcessStats",
            self.process_stats.ensure_ready(),
            &mut failures,
        );
        finish_failures(
            "ActivityManager shutdown dependencies are not ready",
            failures,
        )
    }

    fn shutdown(&self, timeout_millis: i64) -> Result<bool, String> {
        let mut failures = Vec::new();
        let booted = match self.boot_state.booted() {
            Ok(booted) => Some(booted),
            Err(error) => {
                failures.push(format!("AMS boot state: {error}"));
                None
            }
        };
        let activity_task_manager_timed_out = booted.and_then(|booted| {
            match self
                .activity_task_manager
                .shutting_down(booted, timeout_millis)
            {
                Ok(timed_out) => Some(timed_out),
                Err(error) => {
                    failures.push(format!("ActivityTaskManager: {error}"));
                    None
                }
            }
        });

        // Each owner gets its one real persistence opportunity even if an earlier owner failed.
        collect_failure("AppOps", self.app_ops.shutdown(), &mut failures);
        collect_failure(
            "UsageStats",
            self.usage_stats.prepare_shutdown(),
            &mut failures,
        );
        collect_failure("BatteryStats", self.battery_stats.shutdown(), &mut failures);
        collect_failure("ProcessStats", self.process_stats.shutdown(), &mut failures);

        if failures.is_empty() {
            Ok(activity_task_manager_timed_out.unwrap_or(false))
        } else {
            Err(format!(
                "ActivityManager shutdown failed: {}",
                failures.join("; ")
            ))
        }
    }
}

#[derive(Default)]
struct ShutdownBroadcastCompletion {
    complete: Mutex<bool>,
    wake: Condvar,
}

impl ShutdownBroadcastCompletion {
    fn wait(&self, timeout_millis: i64) -> Result<ActivityManagerShutdownTimedResult, String> {
        let complete = self
            .complete
            .lock()
            .map_err(|_| "shutdown broadcast completion lock poisoned".to_owned())?;
        let (complete, _) = self
            .wake
            .wait_timeout_while(
                complete,
                Duration::from_millis(timeout_millis as u64),
                |complete| !*complete,
            )
            .map_err(|_| "shutdown broadcast completion wait poisoned".to_owned())?;
        Ok(if *complete {
            ActivityManagerShutdownTimedResult::Complete
        } else {
            ActivityManagerShutdownTimedResult::TimedOut
        })
    }
}

impl ShutdownBroadcastCompletion {
    fn action_done(&self) {
        let mut complete = self
            .complete
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *complete = true;
        self.wake.notify_all();
    }
}

// Original ShutdownThread's IIntentReceiver.Stub posts actionDone to its own mHandler after
// the callback arrives through system ProcessRecord/FgThread/ApplicationThread.
struct ShutdownResultReceiver {
    handler: Handler,
    completion: Arc<ShutdownBroadcastCompletion>,
}
impl BroadcastLocalResultReceiver for ShutdownResultReceiver {
    fn perform_receive(&self, _delivery: BroadcastDelivery)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let completion = self.completion.clone();
        let _posted = HandlerExecutor::new(&self.handler).execute(move || completion.action_done());
        Ok(())
    }
}

fn shutdown_broadcast_request() -> BroadcastRequest {
    BroadcastRequest {
        intent: Intent {
            action: Some(ACTION_SHUTDOWN.to_owned()),
            flags: FLAG_RECEIVER_FOREGROUND | FLAG_RECEIVER_REGISTERED_ONLY,
            ..Intent::default()
        },
        payload: BroadcastPayload::default(),
        payload_filter: None,
        resolved_type: None,
        required_permissions: Vec::new(),
        excluded_permissions: Vec::new(),
        excluded_packages: Vec::new(),
        app_op: None,
        options: BroadcastOptions {
            delivery_group_policy: BroadcastDeliveryGroupPolicy::All,
            ..BroadcastOptions::default()
        },
        result_to: None,
        initial_result: BroadcastResult::default(),
        ordered: false,
        sticky: false,
        user_id: USER_ALL,
        timeout_exempt: false,
        share_identity: false,
        background_start_privileges: BackgroundStartPrivileges::None,
    }
}

fn collect_failure(owner: &str, result: Result<(), String>, failures: &mut Vec<String>) {
    if let Err(error) = result {
        failures.push(format!("{owner}: {error}"));
    }
}

fn finish_failures(context: &str, failures: Vec<String>) -> Result<(), String> {
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("{context}: {}", failures.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Calls {
        events: Mutex<Vec<String>>,
        fail_app_ops: Mutex<bool>,
        fail_battery_stats: Mutex<bool>,
    }

    impl Calls {
        fn event(&self, event: impl Into<String>) {
            self.events.lock().unwrap().push(event.into());
        }

        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
    }

    impl ActivityManagerBootStateSource for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn booted(&self) -> Result<bool, String> {
            self.event("booted");
            Ok(true)
        }
    }

    impl ActivityTaskManagerShutdownEndpoint for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutting_down(&self, booted: bool, timeout_millis: i64) -> Result<bool, String> {
            self.event(format!("atm:{booted}:{timeout_millis}"));
            Ok(true)
        }
    }

    impl ActivityManagerAppOpsShutdownEndpoint for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutdown(&self) -> Result<(), String> {
            self.event("appops");
            if *self.fail_app_ops.lock().unwrap() {
                Err("write failed".to_owned())
            } else {
                Ok(())
            }
        }
    }

    impl ActivityManagerUsageStatsShutdownEndpoint for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn prepare_shutdown(&self) -> Result<(), String> {
            self.event("usage");
            Ok(())
        }
    }

    impl ActivityManagerBatteryStatsShutdownEndpoint for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutdown(&self) -> Result<(), String> {
            self.event("battery");
            if *self.fail_battery_stats.lock().unwrap() {
                Err("persist failed".to_owned())
            } else {
                Ok(())
            }
        }
    }

    impl ActivityManagerProcessStatsShutdownEndpoint for Calls {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutdown(&self) -> Result<(), String> {
            self.event("process");
            Ok(())
        }
    }

    fn lifecycle(calls: Arc<Calls>) -> ActivityManagerShutdownLifecycle {
        ActivityManagerShutdownLifecycle {
            boot_state: calls.clone(),
            activity_task_manager: calls.clone(),
            app_ops: calls.clone(),
            usage_stats: calls.clone(),
            battery_stats: calls.clone(),
            process_stats: calls,
        }
    }

    #[test]
    fn shutdown_broadcast_has_exact_api34_envelope() {
        let request = shutdown_broadcast_request();
        assert_eq!(request.intent.action.as_deref(), Some(ACTION_SHUTDOWN));
        assert_eq!(
            request.intent.flags,
            FLAG_RECEIVER_FOREGROUND | FLAG_RECEIVER_REGISTERED_ONLY
        );
        assert_eq!(request.user_id, USER_ALL);
        assert!(!request.ordered);
        assert!(!request.sticky);
        assert!(request.required_permissions.is_empty());
        assert_eq!(request.payload, BroadcastPayload::default());
        assert!(request.result_to.is_none());
        assert!(!request.timeout_exempt);
        assert!(!request.share_identity);
    }

    #[test]
    fn lifecycle_preserves_order_and_atm_timeout_result() {
        let calls = Arc::new(Calls::default());
        assert!(lifecycle(calls.clone()).shutdown(10_000).unwrap());
        assert_eq!(
            calls.events(),
            [
                "booted",
                "atm:true:10000",
                "appops",
                "usage",
                "battery",
                "process"
            ]
        );
    }

    #[test]
    fn lifecycle_attempts_every_persistence_owner_before_reporting_failures() {
        let calls = Arc::new(Calls::default());
        *calls.fail_app_ops.lock().unwrap() = true;
        *calls.fail_battery_stats.lock().unwrap() = true;
        let error = lifecycle(calls.clone()).shutdown(10_000).unwrap_err();
        assert_eq!(
            calls.events(),
            [
                "booted",
                "atm:true:10000",
                "appops",
                "usage",
                "battery",
                "process"
            ]
        );
        assert!(error.contains("AppOps: write failed"));
        assert!(error.contains("BatteryStats: persist failed"));
    }

    #[test]
    fn completion_wait_distinguishes_callback_from_timeout_without_new_worker() {
        let completed = ShutdownBroadcastCompletion::default();
        completed.action_done();
        assert_eq!(
            completed.wait(0).unwrap(),
            ActivityManagerShutdownTimedResult::Complete
        );
        assert_eq!(
            ShutdownBroadcastCompletion::default().wait(0).unwrap(),
            ActivityManagerShutdownTimedResult::TimedOut
        );
    }
}
