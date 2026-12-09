// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 clean shutdown/reboot coordinator.
//!
//! The coordinator owns only `PowerManagerService`/`ShutdownThread` sequencing and checkpoints.
//! Broadcast, ActivityManager, Package, telephony, recovery, UI and init remain mandatory narrow
//! owner edges. No edge may report readiness until it is connected to its real authority.

use crate::native_power::{effects::ShutdownEffects, PowerError};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub const SHUTDOWN_BROADCAST_TIMEOUT_MILLIS: i64 = 10_000;
pub const SHUTDOWN_CHECKPOINT_DUMP_TIMEOUT_MILLIS: i64 = 10_000;
pub const SHUTDOWN_RADIO_TIMEOUT_MILLIS: i64 = 12_000;
pub const SHUTDOWN_RADIO_POLL_MILLIS: i64 = 100;
pub const SHUTDOWN_UNCRYPT_TIMEOUT_MILLIS: i64 = 15 * 60_000;
pub const SHUTDOWN_VIBRATE_MILLIS: i64 = 500;
pub const MAX_SHUTDOWN_CHECKPOINTS: usize = 100;
pub const MAX_SHUTDOWN_CHECKPOINT_DUMP_FILES: usize = 20;
pub const SHUTDOWN_CHECKPOINTS_PATH: &str = "/data/system/shutdown-checkpoints/checkpoints";
pub const SHUTDOWN_METRICS_PATH: &str = "/data/system/shutdown-metrics";

const REBOOT_USERSPACE: &str = "userspace";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShutdownMode {
    Shutdown,
    Reboot,
    RebootSafeMode,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShutdownRequest {
    pub mode: ShutdownMode,
    pub confirm: bool,
    pub reason: Option<String>,
    /// API-34's determinate progress path is used only when recovery-update still needs uncrypt.
    pub uncrypt_needed: bool,
}

impl ShutdownRequest {
    fn reboot(confirm: bool, reason: Option<&str>) -> Self {
        Self {
            mode: ShutdownMode::Reboot,
            confirm,
            reason: reason.map(str::to_owned),
            uncrypt_needed: false,
        }
    }

    fn reboot_safe_mode(confirm: bool) -> Self {
        Self {
            mode: ShutdownMode::RebootSafeMode,
            confirm,
            // The Binder checkpoint uses "safemode", but ShutdownThread sets mReason to null and
            // communicates safe mode only through persist.sys.safemode.
            reason: None,
            uncrypt_needed: false,
        }
    }

    fn shutdown(confirm: bool, reason: Option<&str>) -> Self {
        Self {
            mode: ShutdownMode::Shutdown,
            confirm,
            reason: reason.map(str::to_owned),
            uncrypt_needed: false,
        }
    }

    fn rebooting(&self) -> bool {
        self.mode != ShutdownMode::Shutdown
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimedStepResult {
    Complete,
    TimedOut,
}

/// One original ShutdownThread worker, started from the UI Runnable. It must use
/// the shared Android Thread owner and retain failures for the thread uncaught path.
pub trait ShutdownWorkerEffects: Send + Sync {
    fn start_shutdown_worker(&self,
        work: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<(), CallbackFailure>;
}

/// The UI half is fixed to PMS's actual UiThread Handler and Runnable monitor.
/// The worker remains a distinct ShutdownThread owner dependency.
pub struct SharedRuntimeShutdownExecutor {
    ui_handler: Handler,
    worker: Arc<dyn ShutdownWorkerEffects>,
}

impl SharedRuntimeShutdownExecutor {
    pub fn new(ui_handler: Handler, worker: Arc<dyn ShutdownWorkerEffects>) -> Arc<Self> {
        Arc::new(Self { ui_handler, worker })
    }
}

impl ShutdownExecutorEffects for SharedRuntimeShutdownExecutor {
    fn dispatch_on_ui(&self,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>, wait: bool)
        -> Result<(), CallbackFailure> {
        crate::native_power::pms_shutdown_runnable::dispatch_and_wait(&self.ui_handler, task, wait)
    }

    fn start_shutdown_worker(&self,
        work: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<(), CallbackFailure> {
        self.worker.start_shutdown_worker(work)
    }
}

pub trait ShutdownExecutorEffects: Send + Sync {
    fn dispatch_on_ui(&self,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>, wait: bool)
        -> Result<(), CallbackFailure>;
    fn start_shutdown_worker(&self,
        work: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<(), CallbackFailure>;
}

/// D04/D09 presentation and Power wake-lock boundary executed on the UI Looper before the worker.
pub trait ShutdownPresentationEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn confirm_or_begin(
        &self,
        request: &ShutdownRequest,
        begin: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) -> Result<(), CallbackFailure>;
    fn begin(&self, request: &ShutdownRequest) -> Result<(), String>;
    fn set_progress(&self, percent: u8) -> Result<(), String>;
}

/// D03 ActivityManager shutdown broadcast and service stop edges.
pub trait ShutdownActivityEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn broadcast_shutdown(&self, timeout_millis: i64) -> Result<TimedStepResult, String>;
    fn shutdown(&self, timeout_millis: i64) -> Result<(), String>;
}

/// D02 PackageManager's synchronous settings/persistence shutdown edge.
pub trait ShutdownPackageEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
}

/// Telephony's bounded radio shutdown edge.
pub trait ShutdownRadioEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self, timeout_millis: i64, poll_millis: i64) -> Result<TimedStepResult, String>;
}

/// RecoverySystem/uncrypt owner. The owner performs its API-34 bounded worker operation and owns
/// `/cache/recovery/{uncrypt_file,block.map,uncrypt_status}`.
pub trait ShutdownRecoveryEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn uncrypt_needed(&self, reason: Option<&str>) -> Result<bool, String>;
    fn uncrypt(
        &self,
        timeout_millis: i64,
        progress: Arc<dyn Fn(u8) + Send + Sync>,
    ) -> Result<TimedStepResult, String>;
    fn record_uncrypt_timeout(&self, timeout_millis: i64) -> Result<(), String>;
}

pub trait ShutdownUserEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn safe_boot_allowed(&self) -> Result<bool, String>;
}

/// RescueParty's early-boot factory-reset decision. It owns no shutdown state.
pub trait ShutdownRescueEffects: Send + Sync {
    fn attempting_factory_reset(&self) -> bool;
}

pub trait ShutdownVibratorEffects: Send + Sync {
    fn vibrate_and_wait(&self, duration_millis: i64) -> Result<(), String>;
}

/// Mature init/property authority. `low_level_reboot` waits API-34's 20 seconds and returns an
/// error if init did not replace the process; its caller then falls back to shutdown.
pub trait ShutdownInitEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn userspace_reboot_supported(&self) -> bool;
    fn set_shutdown_action(&self, reboot: bool, reason: Option<&str>) -> Result<(), String>;
    fn set_safe_mode(&self) -> Result<(), String>;
    fn last_shutdown_reason(&self) -> Result<i32, String>;
    fn low_level_reboot(&self, reason: Option<&str>) -> Result<(), String>;
    fn low_level_shutdown(&self, reason: Option<&str>) -> Result<(), String>;
}

pub trait ShutdownCheckpointDump: Send {
    fn wait(self: Box<Self>, timeout_millis: i64);
}

/// ShutdownThread catches `Exception` from PreRebootLogger.log, but not `Error`. The producer
/// retains its original cause and declares that boundary explicitly instead of passing a String
/// or treating every failure as best-effort.
pub enum PreRebootLogFailure {
    Exception(CallbackFailure),
    Uncaught(CallbackFailure),
}

/// Power-owned diagnostics/persistence edges. Failures after the sequence starts are reported but
/// retain API-34's best-effort progression unless the corresponding owner method is mandatory.
pub trait ShutdownDiagnosticsEffects: Send + Sync {
    fn wall_time_millis(&self) -> i64;
    fn start_checkpoint_dump(
        &self,
        checkpoints: Arc<NativeShutdownCheckPoints>,
    ) -> Result<Box<dyn ShutdownCheckpointDump>, CallbackFailure>;
    /// ShutdownThread catches only the producer's original `Exception` category.
    fn log_pre_reboot(&self) -> Result<(), PreRebootLogFailure>;
    /// Caught IOException cases are logged inside the real metrics producer.
    fn save_metrics(&self, request: &ShutdownRequest) -> Result<(), CallbackFailure>;
    fn metric_shutdown_start(&self);
    fn metric_started(&self, key: &'static str);
    fn metric_ended(&self, key: &'static str) -> Result<(), CallbackFailure>;
    fn report(&self, message: &str);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ShutdownCheckPointOrigin {
    SystemServer { backtrace: String },
    Binder { calling_pid: i32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShutdownCheckPoint {
    pub timestamp_millis: i64,
    pub reason: Option<String>,
    pub origin: ShutdownCheckPointOrigin,
}

pub struct NativeShutdownCheckPoints {
    system_server_pid: i32,
    diagnostics: Arc<dyn ShutdownDiagnosticsEffects>,
    records: Mutex<VecDeque<ShutdownCheckPoint>>,
}

impl NativeShutdownCheckPoints {
    pub fn new(
        system_server_pid: i32,
        diagnostics: Arc<dyn ShutdownDiagnosticsEffects>,
    ) -> Arc<Self> {
        Arc::new(Self {
            system_server_pid,
            diagnostics,
            records: Mutex::new(VecDeque::new()),
        })
    }

    pub fn record_binder(&self, calling_pid: i32, reason: Option<&str>)
        -> Result<(), CallbackFailure> {
        crate::native_power::shutdown_checkpoint_dump::prepare_date_format()?;
        let timestamp_millis = self.diagnostics.wall_time_millis();
        let origin = if calling_pid == self.system_server_pid {
            ShutdownCheckPointOrigin::SystemServer {
                backtrace: Backtrace::force_capture().to_string(),
            }
        } else {
            ShutdownCheckPointOrigin::Binder { calling_pid }
        };
        self.push(timestamp_millis, origin, reason);
        Ok(())
    }

    pub fn record_system_server(&self, reason: Option<&str>)
        -> Result<(), CallbackFailure> {
        crate::native_power::shutdown_checkpoint_dump::prepare_date_format()?;
        let timestamp_millis = self.diagnostics.wall_time_millis();
        self.push(timestamp_millis,
            ShutdownCheckPointOrigin::SystemServer {
                backtrace: Backtrace::force_capture().to_string(),
            },
            reason,
        );
        Ok(())
    }

    pub fn snapshot(&self) -> Vec<ShutdownCheckPoint> {
        self.records.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().cloned().collect()
    }

    fn push(&self, timestamp_millis: i64, origin: ShutdownCheckPointOrigin,
        reason: Option<&str>) {
        let mut records = self.records.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        records.push_back(ShutdownCheckPoint {
            timestamp_millis,
            reason: reason.map(str::to_owned),
            origin,
        });
        while records.len() > MAX_SHUTDOWN_CHECKPOINTS {
            records.pop_front();
        }
    }
}

pub struct NativeShutdownDependencies {
    pub executor: Arc<dyn ShutdownExecutorEffects>,
    pub presentation: Arc<dyn ShutdownPresentationEffects>,
    pub activity: Arc<dyn ShutdownActivityEffects>,
    pub package: Arc<dyn ShutdownPackageEffects>,
    pub radio: Arc<dyn ShutdownRadioEffects>,
    pub recovery: Arc<dyn ShutdownRecoveryEffects>,
    pub user: Arc<dyn ShutdownUserEffects>,
    pub rescue: Arc<dyn ShutdownRescueEffects>,
    pub vibrator: Arc<dyn ShutdownVibratorEffects>,
    pub init: Arc<dyn ShutdownInitEffects>,
    pub diagnostics: Arc<dyn ShutdownDiagnosticsEffects>,
    pub checkpoints: Arc<NativeShutdownCheckPoints>,
}

struct ShutdownSequence {
    presentation: Arc<dyn ShutdownPresentationEffects>,
    activity: Arc<dyn ShutdownActivityEffects>,
    package: Arc<dyn ShutdownPackageEffects>,
    radio: Arc<dyn ShutdownRadioEffects>,
    recovery: Arc<dyn ShutdownRecoveryEffects>,
    vibrator: Arc<dyn ShutdownVibratorEffects>,
    init: Arc<dyn ShutdownInitEffects>,
    diagnostics: Arc<dyn ShutdownDiagnosticsEffects>,
    checkpoints: Arc<NativeShutdownCheckPoints>,
}

pub struct NativeShutdownCoordinator {
    executor: Arc<dyn ShutdownExecutorEffects>,
    user: Arc<dyn ShutdownUserEffects>,
    rescue: Arc<dyn ShutdownRescueEffects>,
    init: Arc<dyn ShutdownInitEffects>,
    checkpoints: Arc<NativeShutdownCheckPoints>,
    sequence: Arc<ShutdownSequence>,
    started: Arc<Mutex<bool>>,
}

impl NativeShutdownCoordinator {
    pub fn new(dependencies: NativeShutdownDependencies) -> Arc<Self> {
        let sequence = Arc::new(ShutdownSequence {
            presentation: dependencies.presentation,
            activity: dependencies.activity,
            package: dependencies.package,
            radio: dependencies.radio,
            recovery: dependencies.recovery,
            vibrator: dependencies.vibrator,
            init: dependencies.init.clone(),
            diagnostics: dependencies.diagnostics.clone(),
            checkpoints: dependencies.checkpoints.clone(),
        });
        Arc::new(Self {
            executor: dependencies.executor,
            user: dependencies.user,
            rescue: dependencies.rescue,
            init: dependencies.init,
            checkpoints: dependencies.checkpoints,
            sequence,
            started: Arc::new(Mutex::new(false)),
        })
    }

    fn dispatch(&self, request: ShutdownRequest, wait: bool,
        system_ready: bool) -> Result<(), PowerError> {
        // These two PMS checks precede its UI Message. None of the later UI or
        // worker dependencies is a Binder-caller readiness preflight.
        if request.reason.as_deref() == Some(REBOOT_USERSPACE)
            && !self.init.userspace_reboot_supported()
        {
            return Err(PowerError::Context(binder::Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Attempted userspace reboot on a device that doesn't support it"),
            )));
        }
        if !system_ready {
            if self.rescue.attempting_factory_reset() {
                self.init
                    .low_level_reboot(request.reason.as_deref())
                    .map_err(PowerError::Environment)?;
            } else {
                return Err(PowerError::IllegalState(
                    "Too early to call shutdown() or reboot()".to_owned()));
            }
        }
        let sequence = self.sequence.clone();
        let started = self.started.clone();
        let executor = self.executor.clone();
        let checkpoints = self.checkpoints.clone();
        let user = self.user.clone();
        self.executor.dispatch_on_ui(Box::new(move || {
            // rebootSafeMode checks the user restriction on the UI Looper before
            // setting ShutdownThread's static request fields.
            if request.mode == ShutdownMode::RebootSafeMode
                && !user.safe_boot_allowed().map_err(|error|
                    CallbackFailure::new(PowerError::Environment(error)))? {
                return Ok(());
            }
            let mut request = request;
            if *started.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
                return Ok(());
            }
            // ShutdownThread records a second system-server checkpoint on the UI Looper,
            // before displaying confirmation and before marking the sequence started.
            checkpoints.record_system_server(None)?;
            request.uncrypt_needed = request.reason.as_deref()
                .map_or(false, |reason| reason.starts_with("recovery-update"))
                && sequence.recovery.uncrypt_needed(request.reason.as_deref())
                    .map_err(|error| CallbackFailure::new(PowerError::Environment(error)))?;
            let begin_presentation = sequence.presentation.clone();
            let confirmation_presentation = sequence.presentation.clone();
            let worker_sequence = sequence.clone();
            let begin_request = request.clone();
            confirmation_presentation.confirm_or_begin(
                &request,
                Box::new(move || {
                    let mut guard = started.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if *guard {
                        return Ok(());
                    }
                    *guard = true;
                    drop(guard);
                    begin_presentation.begin(&begin_request).map_err(|error|
                        CallbackFailure::new(PowerError::Environment(error)))?;
                    let worker_request = begin_request.clone();
                    executor.start_shutdown_worker(Box::new(move ||
                        worker_sequence.run(&worker_request)))
                }),
            )
        }), wait).map_err(|failure| PowerError::Context(
            native_framework::native_binder_death::failure::callback_failure_to_status(failure)))
    }
}

impl ShutdownEffects for NativeShutdownCoordinator {
    fn record_checkpoint(&self, calling_pid: i32, reason: Option<&str>) -> Result<(), PowerError> {
        self.checkpoints.record_binder(calling_pid, reason).map_err(PowerError::Shutdown)
    }

    fn reboot(&self, confirm: bool, reason: Option<&str>, wait: bool,
        system_ready: bool) -> Result<(), PowerError> {
        self.dispatch(ShutdownRequest::reboot(confirm, reason), wait, system_ready)
    }

    fn reboot_safe_mode(&self, confirm: bool, wait: bool,
        system_ready: bool) -> Result<(), PowerError> {
        self.dispatch(ShutdownRequest::reboot_safe_mode(confirm), wait, system_ready)
    }

    fn shutdown(&self, confirm: bool, reason: Option<&str>, wait: bool,
        system_ready: bool) -> Result<(), PowerError> {
        self.dispatch(ShutdownRequest::shutdown(confirm, reason), wait, system_ready)
    }

    fn crash_system_server(&self, message: &str) -> ! {
        panic!("PowerManagerService.crash(): {message}")
    }

    fn last_shutdown_reason(&self) -> Result<i32, PowerError> {
        self.init.last_shutdown_reason().map_err(PowerError::Environment)
    }
}

impl ShutdownSequence {
    fn run(&self, request: &ShutdownRequest) -> Result<(), CallbackFailure> {
        self.diagnostics.metric_shutdown_start();
        self.diagnostics.metric_started(crate::native_power::shutdown_metrics::SYSTEM_SERVER);
        // Thread.start failures escape ShutdownThread.run; FileDumperThread retains this same
        // checkpoint instance and snapshots only while actually writing the AtomicFile.
        let checkpoint_dump = self.diagnostics
            .start_checkpoint_dump(self.checkpoints.clone())?;

        self.init
            .set_shutdown_action(request.rebooting(), request.reason.as_deref())
            .map_err(shutdown_environment)?;
        if request.mode == ShutdownMode::RebootSafeMode {
            self.init.set_safe_mode().map_err(shutdown_environment)?;
        }

        match self.diagnostics.log_pre_reboot() {
            Ok(()) => {}
            Err(PreRebootLogFailure::Exception(error)) => self.diagnostics.report(
                &format!("Failed to log pre-reboot information: {error}")),
            Err(PreRebootLogFailure::Uncaught(error)) => return Err(error),
        }

        self.diagnostics.metric_started(crate::native_power::shutdown_metrics::SEND_BROADCAST);
        match self
            .activity
            .broadcast_shutdown(SHUTDOWN_BROADCAST_TIMEOUT_MILLIS)
        {
            Ok(TimedStepResult::Complete) => {}
            Ok(TimedStepResult::TimedOut) => {
                self.diagnostics.report("shutdown broadcast timed out")
            }
            Err(error) => return Err(shutdown_environment(error)),
        }
        self.diagnostics.metric_ended(crate::native_power::shutdown_metrics::SEND_BROADCAST)?;
        if request.uncrypt_needed {
            let _ = self.presentation.set_progress(2);
        }

        self.diagnostics.metric_started(crate::native_power::shutdown_metrics::ACTIVITY_MANAGER);
        if let Err(error) = self.activity.shutdown(SHUTDOWN_BROADCAST_TIMEOUT_MILLIS) {
            self.diagnostics
                .report(&format!("ActivityManager shutdown failed: {error}"));
        }
        self.diagnostics.metric_ended(crate::native_power::shutdown_metrics::ACTIVITY_MANAGER)?;
        if request.uncrypt_needed {
            let _ = self.presentation.set_progress(4);
        }

        self.diagnostics.metric_started(crate::native_power::shutdown_metrics::PACKAGE_MANAGER);
        self.package.shutdown().map_err(shutdown_environment)?;
        self.diagnostics.metric_ended(crate::native_power::shutdown_metrics::PACKAGE_MANAGER)?;
        if request.uncrypt_needed {
            let _ = self.presentation.set_progress(6);
        }

        self.diagnostics.metric_started(crate::native_power::shutdown_metrics::RADIOS);
        match self.radio.shutdown(SHUTDOWN_RADIO_TIMEOUT_MILLIS, SHUTDOWN_RADIO_POLL_MILLIS) {
            Ok(TimedStepResult::Complete) => {}
            Ok(TimedStepResult::TimedOut) => self.diagnostics.report("radio shutdown timed out"),
            Err(error) => return Err(shutdown_environment(error)),
        }
        self.diagnostics.metric_ended(crate::native_power::shutdown_metrics::RADIOS)?;
        if request.uncrypt_needed {
            let _ = self.presentation.set_progress(18);
        }

        if request.uncrypt_needed {
            let _ = self.presentation.set_progress(20);
            let presentation = self.presentation.clone();
            let progress = Arc::new(move |status: u8| {
                let scaled = if status >= 100 {
                    100
                } else {
                    20 + ((u16::from(status) * 80) / 100) as u8
                };
                let _ = presentation.set_progress(scaled);
            });
            match self
                .recovery
                .uncrypt(SHUTDOWN_UNCRYPT_TIMEOUT_MILLIS, progress)
            {
                Ok(TimedStepResult::Complete) => {}
                Ok(TimedStepResult::TimedOut) => {
                    self.diagnostics.report("uncrypt timed out");
                    if let Err(error) = self
                        .recovery
                        .record_uncrypt_timeout(SHUTDOWN_UNCRYPT_TIMEOUT_MILLIS)
                    {
                        self.diagnostics
                            .report(&format!("failed to record uncrypt timeout: {error}"));
                    }
                }
                Err(error) => self.diagnostics.report(&format!("uncrypt failed: {error}")),
            }
        }

        checkpoint_dump.wait(SHUTDOWN_CHECKPOINT_DUMP_TIMEOUT_MILLIS);
        self.diagnostics.metric_ended(crate::native_power::shutdown_metrics::SYSTEM_SERVER)?;
        self.diagnostics.save_metrics(request)?;

        match request.mode {
            ShutdownMode::Reboot | ShutdownMode::RebootSafeMode => {
                let error = self
                    .init
                    .low_level_reboot(request.reason.as_deref())
                    .err()
                    .unwrap_or_else(|| "low-level reboot returned unexpectedly".to_owned());
                self.diagnostics.report(&error);
                self.init.low_level_shutdown(None).map_err(shutdown_environment)
            }
            ShutdownMode::Shutdown => {
                if let Err(error) = self.vibrator.vibrate_and_wait(SHUTDOWN_VIBRATE_MILLIS) {
                    self.diagnostics
                        .report(&format!("shutdown vibration failed: {error}"));
                }
                self.init.low_level_shutdown(request.reason.as_deref())
                    .map_err(shutdown_environment)
            }
        }
    }
}

fn shutdown_environment(error: String) -> CallbackFailure {
    CallbackFailure::new(PowerError::Environment(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct FakePlatform {
        events: Mutex<Vec<String>>,
        safe_boot_allowed: AtomicBool,
        userspace_supported: AtomicBool,
        uncrypt_needed: AtomicBool,
    }

    impl FakePlatform {
        fn event(&self, value: impl Into<String>) {
            self.events.lock().unwrap().push(value.into());
        }

        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
    }

    impl ShutdownExecutorEffects for FakePlatform {
        fn dispatch_on_ui(&self,
            task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>, _wait: bool)
            -> Result<(), CallbackFailure> {
            self.event("ui");
            task()
        }

        fn start_shutdown_worker(&self,
            work: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
            -> Result<(), CallbackFailure> {
            self.event("worker");
            work()
        }
    }

    impl ShutdownPresentationEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn confirm_or_begin(
            &self,
            request: &ShutdownRequest,
            begin: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
        ) -> Result<(), CallbackFailure> {
            self.event(format!("confirm:{:?}:{}", request.mode, request.confirm));
            begin()
        }

        fn begin(&self, request: &ShutdownRequest) -> Result<(), String> {
            self.event(format!("present:{:?}", request.reason));
            Ok(())
        }

        fn set_progress(&self, percent: u8) -> Result<(), String> {
            self.event(format!("progress:{percent}"));
            Ok(())
        }
    }

    impl ShutdownActivityEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn broadcast_shutdown(&self, timeout_millis: i64) -> Result<TimedStepResult, String> {
            self.event(format!("broadcast:{timeout_millis}"));
            Ok(TimedStepResult::Complete)
        }

        fn shutdown(&self, timeout_millis: i64) -> Result<(), String> {
            self.event(format!("am:{timeout_millis}"));
            Ok(())
        }
    }

    impl ShutdownPackageEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutdown(&self) -> Result<(), String> {
            self.event("package");
            Ok(())
        }
    }

    impl ShutdownRadioEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn shutdown(
            &self,
            timeout_millis: i64,
            poll_millis: i64,
        ) -> Result<TimedStepResult, String> {
            self.event(format!("radio:{timeout_millis}:{poll_millis}"));
            Ok(TimedStepResult::Complete)
        }
    }

    impl ShutdownRecoveryEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn uncrypt_needed(&self, reason: Option<&str>) -> Result<bool, String> {
            self.event(format!("uncrypt-needed:{reason:?}"));
            Ok(self.uncrypt_needed.load(Ordering::SeqCst))
        }

        fn uncrypt(
            &self,
            timeout_millis: i64,
            progress: Arc<dyn Fn(u8) + Send + Sync>,
        ) -> Result<TimedStepResult, String> {
            self.event(format!("uncrypt:{timeout_millis}"));
            progress(50);
            progress(100);
            Ok(TimedStepResult::Complete)
        }

        fn record_uncrypt_timeout(&self, timeout_millis: i64) -> Result<(), String> {
            self.event(format!("uncrypt-timeout:{timeout_millis}"));
            Ok(())
        }
    }

    impl ShutdownUserEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn safe_boot_allowed(&self) -> Result<bool, String> {
            Ok(self.safe_boot_allowed.load(Ordering::SeqCst))
        }
    }

    impl ShutdownRescueEffects for FakePlatform {
        fn attempting_factory_reset(&self) -> bool {
            false
        }
    }

    impl ShutdownVibratorEffects for FakePlatform {
        fn vibrate_and_wait(&self, duration_millis: i64) -> Result<(), String> {
            self.event(format!("vibrate:{duration_millis}"));
            Ok(())
        }
    }

    impl ShutdownInitEffects for FakePlatform {
        fn ensure_ready(&self) -> Result<(), String> {
            Ok(())
        }

        fn userspace_reboot_supported(&self) -> bool {
            self.userspace_supported.load(Ordering::SeqCst)
        }

        fn set_shutdown_action(&self, reboot: bool, reason: Option<&str>) -> Result<(), String> {
            self.event(format!("assurance:{reboot}:{reason:?}"));
            Ok(())
        }

        fn set_safe_mode(&self) -> Result<(), String> {
            self.event("safe-mode");
            Ok(())
        }

        fn last_shutdown_reason(&self) -> Result<i32, String> {
            Ok(2)
        }

        fn low_level_reboot(&self, reason: Option<&str>) -> Result<(), String> {
            self.event(format!("reboot:{reason:?}"));
            Err("unexpected return from low-level reboot".to_owned())
        }

        fn low_level_shutdown(&self, reason: Option<&str>) -> Result<(), String> {
            self.event(format!("shutdown:{reason:?}"));
            Ok(())
        }
    }

    struct FakeDump(Arc<FakePlatform>);

    impl ShutdownCheckpointDump for FakeDump {
        fn wait(self: Box<Self>, timeout_millis: i64) {
            self.0.event(format!("checkpoint-wait:{timeout_millis}"));
        }
    }

    struct FakeDiagnostics(Arc<FakePlatform>);

    impl ShutdownDiagnosticsEffects for FakeDiagnostics {
        fn wall_time_millis(&self) -> i64 {
            1234
        }

        fn start_checkpoint_dump(
            &self,
            checkpoints: Arc<NativeShutdownCheckPoints>,
        ) -> Result<Box<dyn ShutdownCheckpointDump>, CallbackFailure> {
            let records = checkpoints.snapshot();
            self.0.event(format!("checkpoint-dump:{}", records.len()));
            Ok(Box::new(FakeDump(self.0.clone())))
        }

        fn log_pre_reboot(&self) -> Result<(), PreRebootLogFailure> {
            self.0.event("pre-reboot");
            Ok(())
        }

        fn save_metrics(&self, request: &ShutdownRequest) -> Result<(), CallbackFailure> {
            self.0.event(format!("metrics:{:?}", request.mode));
            Ok(())
        }

        fn metric_shutdown_start(&self) {}
        fn metric_started(&self, _: &'static str) {}
        fn metric_ended(&self, _: &'static str) -> Result<(), CallbackFailure> { Ok(()) }

        fn report(&self, message: &str) {
            self.0.event(format!("report:{message}"));
        }
    }

    fn coordinator(fake: Arc<FakePlatform>) -> Arc<NativeShutdownCoordinator> {
        let diagnostics: Arc<dyn ShutdownDiagnosticsEffects> =
            Arc::new(FakeDiagnostics(fake.clone()));
        let checkpoints = NativeShutdownCheckPoints::new(1000, diagnostics.clone());
        NativeShutdownCoordinator::new(NativeShutdownDependencies {
            executor: fake.clone(),
            presentation: fake.clone(),
            activity: fake.clone(),
            package: fake.clone(),
            radio: fake.clone(),
            recovery: fake.clone(),
            user: fake.clone(),
            rescue: fake.clone(),
            vibrator: fake.clone(),
            init: fake,
            diagnostics,
            checkpoints,
        })
    }

    #[test]
    fn reboot_runs_api34_owner_order_and_falls_back_after_reboot_returns() {
        let fake = Arc::new(FakePlatform::default());
        let coordinator = coordinator(fake.clone());
        coordinator
            .record_checkpoint(2000, Some("staged failure"))
            .unwrap();
        coordinator
            .reboot(false, Some("staged failure"), false, true)
            .unwrap();

        assert_eq!(
            fake.events(),
            [
                "ui",
                "confirm:Reboot:false",
                "present:Some(\"staged failure\")",
                "worker",
                "checkpoint-dump:2",
                "assurance:true:Some(\"staged failure\")",
                "pre-reboot",
                "broadcast:10000",
                "am:10000",
                "package",
                "radio:12000:100",
                "checkpoint-wait:10000",
                "metrics:Reboot",
                "reboot:Some(\"staged failure\")",
                "report:unexpected return from low-level reboot",
                "shutdown:None",
            ]
        );
    }

    #[test]
    fn unsupported_userspace_and_disallowed_safe_boot_do_not_dispatch() {
        let fake = Arc::new(FakePlatform::default());
        let coordinator = coordinator(fake.clone());
        assert!(matches!(coordinator.reboot(false, Some(REBOOT_USERSPACE), false, true),
            Err(PowerError::Context(_))));
        coordinator.reboot_safe_mode(false, false, true).unwrap();
        assert!(fake.events().is_empty());
    }

    #[test]
    fn safe_mode_uses_property_but_passes_no_reboot_reason() {
        let fake = Arc::new(FakePlatform::default());
        fake.safe_boot_allowed.store(true, Ordering::SeqCst);
        let coordinator = coordinator(fake.clone());
        coordinator.reboot_safe_mode(false, false, true).unwrap();

        let events = fake.events();
        assert!(events.contains(&"assurance:true:None".to_owned()));
        assert!(events.contains(&"safe-mode".to_owned()));
        assert!(events.contains(&"reboot:None".to_owned()));
        assert!(!events.iter().any(|event| event.contains("safemode")));
    }

    #[test]
    fn recovery_update_uncrypt_owns_the_only_determinate_progress_path() {
        let fake = Arc::new(FakePlatform::default());
        fake.uncrypt_needed.store(true, Ordering::SeqCst);
        let coordinator = coordinator(fake.clone());
        coordinator
            .reboot(false, Some("recovery-update"), false, true)
            .unwrap();

        let events = fake.events();
        assert!(events.contains(&"uncrypt-needed:Some(\"recovery-update\")".to_owned()));
        assert!(events.contains(&"progress:2".to_owned()));
        assert!(events.contains(&"progress:4".to_owned()));
        assert!(events.contains(&"progress:6".to_owned()));
        assert!(events.contains(&"progress:18".to_owned()));
        assert!(events.contains(&"progress:20".to_owned()));
        assert!(events.contains(&"progress:60".to_owned()));
        assert!(events.contains(&"progress:100".to_owned()));
    }

    #[test]
    fn checkpoint_ring_retains_only_latest_hundred_records() {
        let fake = Arc::new(FakePlatform::default());
        let diagnostics: Arc<dyn ShutdownDiagnosticsEffects> = Arc::new(FakeDiagnostics(fake));
        let checkpoints = NativeShutdownCheckPoints::new(1000, diagnostics);
        for pid in 0..105 {
            checkpoints.record_binder(pid, Some("reason")).unwrap();
        }
        let records = checkpoints.snapshot();
        assert_eq!(records.len(), MAX_SHUTDOWN_CHECKPOINTS);
        assert_eq!(
            records.first().unwrap().origin,
            ShutdownCheckPointOrigin::Binder { calling_pid: 5 }
        );
        assert_eq!(
            records.last().unwrap().origin,
            ShutdownCheckPointOrigin::Binder { calling_pid: 104 }
        );
    }
}
