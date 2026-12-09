// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManagerService's API-34 boot-success checkpoint sequencing.
//!
//! AMS finish requests and WMS bootAnimationComplete execute synchronously on their original
//! caller threads. No vold, Power, staged-session or SystemServiceManager state is copied here.

#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_runtime::app_exit_info::AppExitInfoAuthority;
use crate::native_activity_manager_runtime::broadcast::BroadcastLocalResultReceiver;
use crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority;
use crate::native_activity_manager_runtime::process::{ProcessKey, ProcessListAuthority,
    PersistentApplicationStartError, ProcessPersistentApplicationSource,
    ProcessRecordCreationInfo, ProcessStartSpec};
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_throwable_sdk;
use crate::native_package_service::activity_manager_consumer::{ActivityManagerPackageConsumer,
    PackageStoppedStateError, PersistentApplicationInfo, PersistentProcessInfo,
    PersistentProcessStartError};
use crate::native_system_service::{SystemServerInitThreadPoolError, SystemServiceManager};
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use super::attach_policy::ActivityManagerConstantsAuthority;
use crate::native_activity_manager_runtime::pre_boot_notification;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, ReceiverCallbackError};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
#[path = "provisioning.rs"]
mod provisioning;

struct ForceBackgroundCheckListener(ProcessListAuthority);
impl power_manager_internal::LowPowerModeListener for ForceBackgroundCheckListener {
    fn on_low_power_mode_changed(&self, state: power_manager_internal::LowPowerState)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.update_force_background_check(state.battery_saver_enabled)
            .map_err(|error| native_framework::native_handler_runtime::CallbackFailure::from_boxed(error.into()))
    }
}

struct RetainedPersistentApplication {
    package: Arc<ActivityManagerPackageConsumer>,
    info: PersistentApplicationInfo,
    process_info: Option<PersistentProcessInfo>,
}

#[derive(Debug)]
struct PersistentAppStartupError(String);
impl fmt::Display for PersistentAppStartupError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for PersistentAppStartupError {}

fn persistent_native_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(PersistentAppStartupError(message))
}

/// The boot-only PackageManagerInternal edge reached by AMS.addAppLocked. ActiveServices has
/// a different unstop caller/catch policy and must not share this narrowed exception boundary.
trait PersistentPackageUnstop {
    fn set_package_stopped_state_for_ams(&self, package_name: &str, stopped: bool,
        user_id: i32) -> Result<(), PackageStoppedStateError>;
}
impl PersistentPackageUnstop for ActivityManagerPackageConsumer {
    fn set_package_stopped_state_for_ams(&self, package_name: &str, stopped: bool,
        user_id: i32) -> Result<(), PackageStoppedStateError> {
        ActivityManagerPackageConsumer::set_package_stopped_state_for_ams(
            self, package_name, stopped, user_id)
    }
}

impl ProcessPersistentApplicationSource for RetainedPersistentApplication {
    fn resolve_start_spec(&self) -> Result<ProcessStartSpec, PersistentApplicationStartError> {
        self.package.persistent_process_start_spec(&self.info, self.process_info.as_ref())
            .map_err(|error| match error {
                PersistentProcessStartError::NativeArtifactOrInvariant(message) => {
                    PersistentApplicationStartError::NativeArtifactOrInvariant(message)
                }
                PersistentProcessStartError::PermissionGidsProducer(message) => {
                    PersistentApplicationStartError::PermissionGidsProducer(message)
                }
            })
    }
}

struct ActivityManagerLaunchObserver(Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>);
impl crate::native_activity_task_manager::ActivityMetricsLaunchObserver for ActivityManagerLaunchObserver {
    fn on_activity_launched(&self, _id: i64, _component: &native_framework::native_intent::ComponentName, _temperature: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.on_activity_launched()
    }
}

// The exact resultTo object passed into UserController.onBootComplete. Its callback is invoked
// by the ordered LOCKED_BOOT_COMPLETED broadcast on the system ProcessRecord's android.fg
// Handler, then enters AMS and mProcLock before queuing AppProfiler's one BackgroundThread PSS.
struct BootPssResultReceiver {
    processes: ProcessListAuthority,
    profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
}

impl native_framework::native_binder_internal::BinderProxyLimitListener
    for ActivityManagerBootLifecycle {
    fn on_limit_reached(&self, uid: i32) -> Result<(), CallbackFailure> {
        native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
            "ActivityManager", &format!("Uid {uid} sent too many Binders to uid {}",
                native_framework::native_process_uid::my_uid()))
            .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        // Original dumpProxyDebugInfo queries Build.IS_DEBUGGABLE before either UID branch.
        // Registration has no replay. Keep the real future operation explicit rather than
        // substituting empty interface counts or assuming the 6000 limit cannot be reached.
        if native_framework::native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "BinderProxy.dumpProxyDebugInfo interface/per-UID diagnostics are unpaired")));
        }
        if uid == 1000 {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "ActivityManager", "Skipping kill (uid is SYSTEM)");
            return Ok(());
        }
        // Original killUid uses the same AMS permission/identity/proc-lock path, not forceStop
        // or the different permission-change kill entry. VM concurrent-GC is not reintroduced.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "AMS Binder proxy limit killUid original receiver is unpaired")))
    }
}

impl BroadcastLocalResultReceiver for BootPssResultReceiver {
    fn perform_receive(&self,
        _delivery: crate::native_activity_manager_runtime::broadcast::BroadcastDelivery,
    ) -> Result<(), CallbackFailure> {
        self.processes.with_activity_manager_monitor(||
            self.processes.with_process_monitor(||
                self.profiler.request_pss_all_procs_lpr(
                    native_framework::native_handler_runtime::uptime_millis(), true, false)))
    }
}

extern "C" { fn native_activity_manager_log_boot_progress_ams_ready(uptime_ms: i64); }

/// Exact `PowerManager.reboot` reason used when vold cannot commit the boot checkpoint.
pub const CHECKPOINT_COMMIT_FAILED_REBOOT_REASON: &str = "Checkpoint commit failed";

/// AMS's narrow call into StorageManager/vold's existing checkpoint authority.
pub trait ActivityManagerCheckpointCommitEndpoint: Send + Sync {
    /// Performs the live API-34 `IStorageManager.commitChanges()` operation.
    fn commit_changes(&self) -> Result<(), CallbackFailure>;
}

/// AMS's narrow call into the existing PowerManager authority.
pub trait ActivityManagerBootPowerEndpoint: Send + Sync {
    /// Performs `PowerManager.reboot(reason)` as system_server (`confirm=false`, `wait=true`).
    fn reboot(&self, reason: &str) -> Result<(), CallbackFailure>;
}

/// AMS's narrow call into its process-local SystemServiceManager.
pub trait ActivityManagerBootPhaseEndpoint: Send + Sync {
    /// Starts `SystemService.PHASE_BOOT_COMPLETED` and synchronously dispatches that phase.
    fn start_boot_completed_phase(&self, timing: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog) -> Result<(), CallbackFailure>;
}

/// The original Context receiver is registered synchronously before checkpoint commit. The
/// SystemServer adapter retains the returned registration on its original ActivityThread.
pub trait ActivityManagerQueryRestartRegistrationEndpoint: Send + Sync {
    /// Registers ACTION_QUERY_PACKAGE_RESTART with the `package` data scheme on the original
    /// application main Handler. Failure escapes finishBooting at this exact pre-checkpoint step.
    fn register_query_restart_receiver(
        &self, receiver: Box<dyn NativeBroadcastReceiver>) -> Result<(), CallbackFailure>;
}

/// AMS's existing `forceStopPackageLocked(... doit=false, user0, "query restart")` check.
/// Its Package UID lookup and Activity/Process/Service/Provider aggregation remain AMS-owned.
pub trait ActivityManagerQueryRestartCheckEndpoint: Send + Sync {
    /// Null array elements are legal Java String[] members and reach the original method null.
    fn query_force_stop(&self, package_name: Option<&str>) -> Result<bool, CallbackFailure>;
}

struct QueryPackageRestartReceiver(Arc<dyn ActivityManagerQueryRestartCheckEndpoint>);
impl NativeBroadcastReceiver for QueryPackageRestartReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if let Some(Some(packages)) = &delivery.intent.extra_packages {
            for package in packages.iter() {
                if self.0.query_force_stop(package.as_deref())? {
                    let mut result = pending.result();
                    result.code = -1; // Activity.RESULT_OK
                    pending.set_result(result)?;
                    break;
                }
            }
        }
        Ok(())
    }
}

/// AMS's exact in-process call into the one AppOps owner during `systemReady`.
pub trait ActivityManagerAppOpsSystemReadyEndpoint: Send + Sync {
    /// Runs API-34 `AppOpsService.systemReady()` synchronously on AMS's caller thread.
    fn system_ready(&self) -> Result<(), String>;
}

/// AMS's calls to the same BatteryStatsService instance during its original start-apps tail.
pub trait ActivityManagerBatteryStatsSystemReadyEndpoint: Send + Sync {
    /// Runs `BatteryStatsService.onSystemReady()` before either user-history event.
    fn on_system_ready(&self);
    /// Preserves `noteEvent` permission, monitor and Handler-enqueue behavior in its owner.
    fn note_event(&self, code: i32, name: &str, uid: i32) -> Result<(), String>;
}

/// UserManagerInternal operations invoked by AMS UserController's system-user-start callback.
pub trait ActivityManagerSystemUserBootEndpoint: Send + Sync {
    /// Reads the live UserManagerService mode; a missing system user is an error, not false.
    fn headless_system_user_mode(&self) -> Result<bool, String>;
    /// Dispatches the original visibility event after SystemServiceManager.onUserStarting.
    fn on_system_user_visibility_changed(&self, visible: bool) -> Result<(), String>;
}

/// Exact owner instances reached inside API-34 AMS's `systemReady` monitor.
pub(crate) struct ActivityManagerSystemReadyDependencies {
    pub context: NativeApplicationContext,
    pub uri_grants: Option<Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
    pub settings_resources: Arc<dyn ActivityManagerSettingsResources>,
    pub compat: Arc<crate::native_platform_compat_runtime::CompatAuthority>,
    pub compat_settings: native_framework::native_content_settings_client::NativeCompatSettingsClient,
    pub app_errors: crate::native_activity_manager_runtime::app_errors::AppErrorsAuthority,
    pub app_profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
    pub constants: Arc<ActivityManagerConstantsAuthority>,
    pub component_alias: Arc<super::owner::component_alias::ComponentAliasResolver>,
    pub activity_manager_main_handler: Handler,
    pub settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
    pub content_service: Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
    pub target_sdk: i32,
    pub local_device_idle_controller: Arc<ActivityManagerDeviceIdle>,
    pub device_idle: crate::native_activity_manager_runtime::device_idle::ActivityManagerDeviceIdleAuthority,
    pub activity_task_manager: Arc<ActivityTaskManagerAuthority>,
    pub users: Arc<UserControllerAuthority>,
    pub app_ops: Arc<dyn ActivityManagerAppOpsSystemReadyEndpoint>,
    pub battery_stats: Arc<dyn ActivityManagerBatteryStatsSystemReadyEndpoint>,
    pub system_user_boot: Arc<dyn ActivityManagerSystemUserBootEndpoint>,
    pub persistent_package: Arc<ActivityManagerPackageConsumer>,
    pub oom_adjuster: Arc<OomAdjusterAuthority>,
    pub boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    pub app_restriction: Arc<crate::native_activity_manager_runtime::app_restriction_controller::AppRestrictionController>,
    pub device_config: native_device_config_system_server::SystemServerDeviceConfig,
}

/// AMS Context's live Resources; calls retain the original order and AMS monitor boundary.
pub trait ActivityManagerSettingsResources: Send + Sync {
    /// config_customUserSwitchUi, inverted by AMS before assignment.
    fn custom_user_switch_ui(&self) -> Result<bool, String>;
    /// config_multiuserMaxRunningUsers.
    fn max_running_users(&self) -> Result<i32, String>;
    /// config_multiuserDelayUserDataLocking.
    fn delay_user_data_locking(&self) -> Result<bool, String>;
    /// config_appsNotReportingCrashes, passed unchanged to AppErrors.
    fn apps_not_reporting_crashes(&self) -> Result<String, String>;
}

/// AMS-owned settings copied under its original monitor; downstream debug/finish paths remain pending.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ActivityManagerRetrievedSettings {
    /// Current selected debug package.
    pub debug_app: Option<String>,
    /// Boot-time debug package restored after a temporary override.
    pub original_debug_app: Option<String>,
    /// Current wait-for-debugger policy.
    pub wait_for_debugger: bool,
    /// Boot-time wait-for-debugger policy.
    pub original_wait_for_debugger: bool,
    /// Whether stopped activities should always finish.
    pub always_finish_activities: bool,
}

/// Existing owner endpoints invoked by AMS while finalizing a successful boot.
pub struct ActivityManagerBootFinalizationDependencies {
    /// StorageManager/vold checkpoint commit authority, invoked before phase 1000.
    pub checkpoint: Arc<dyn ActivityManagerCheckpointCommitEndpoint>,
    /// Power authority used only when checkpoint commit fails and the device must reboot.
    pub power: Arc<dyn ActivityManagerBootPowerEndpoint>,
    /// Process-local SystemServiceManager authority for `PHASE_BOOT_COMPLETED`.
    pub boot_phase: Arc<dyn ActivityManagerBootPhaseEndpoint>,
    /// Context registration only; the check callback remains the same AMS owner.
    pub query_restart_registration: Arc<dyn ActivityManagerQueryRestartRegistrationEndpoint>,
    /// `forceStopPackageLocked` original check-only path, not a Host policy projection.
    pub query_restart_check: Arc<dyn ActivityManagerQueryRestartCheckEndpoint>,
}

/// Diagnostic observation of AMS's latest boot-finalization operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootFinalizationPhase {
    /// AMS is waiting for both `finishBooting()` and boot-animation completion.
    WaitingForConditions,
    /// AMS is synchronously committing vold's boot checkpoint.
    CommittingCheckpoint,
    /// Context receiver registration failed before any checkpoint or boot-success write.
    QueryRestartRegistrationFailed,
    /// Checkpoint commit failed and AMS is synchronously requesting a Power reboot.
    RequestingReboot,
    /// The checkpoint is durable and SystemServiceManager is dispatching phase 1000.
    StartingBootCompletedPhase,
    /// Checkpoint commit and boot-completed phase dispatch both succeeded.
    BootCompleted,
    /// SystemServiceManager failed while dispatching the boot-completed phase.
    BootPhaseFailed,
}

/// Immutable observation of AMS boot-finalization readiness and terminal state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BootFinalizationSnapshot {
    /// Original mCallFinishBooting pending bit; cleared before entering the actual effects.
    pub finish_requested: bool,
    /// Whether WindowManager reported that the boot animation is complete.
    pub boot_animation_complete: bool,
    /// Current serialized finalization phase, independent of the calling thread.
    pub phase: BootFinalizationPhase,
    /// Most recent owner failure text for diagnostics only.
    pub last_failure: Option<String>,
}

impl Default for BootFinalizationSnapshot {
    fn default() -> Self {
        Self {
            finish_requested: false,
            boot_animation_complete: false,
            phase: BootFinalizationPhase::WaitingForConditions,
            last_failure: None,
        }
    }
}

/// Observable result of one boot-finalization trigger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootFinalizationOutcome {
    /// Boot-animation completion arrived before AMS requested `finishBooting()`.
    WaitingForFinishRequest,
    /// AMS requested `finishBooting()` before boot-animation completion arrived.
    WaitingForBootAnimation,
    /// This trigger committed the checkpoint and completed phase 1000.
    BootCompleted,
}

/// Failure returned by AMS's boot-finalization ordering gate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BootFinalizationError {
    /// Neither vold checkpoint commit nor the mandatory reboot request succeeded.
    CheckpointCommitAndRebootFailed {
        /// Error returned by StorageManager/vold while committing the checkpoint.
        commit_error: CallbackFailure,
        /// Error returned by Power while requesting the mandatory reboot.
        reboot_error: CallbackFailure,
    },
    /// SystemServiceManager failed while dispatching `PHASE_BOOT_COMPLETED`.
    BootPhaseFailed(CallbackFailure),
    /// Original Context receiver registration failed before checkpoint commit.
    QueryRestartRegistrationFailed(CallbackFailure),
}

impl fmt::Display for BootFinalizationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CheckpointCommitAndRebootFailed {
                commit_error,
                reboot_error,
            } => write!(
                formatter,
                "checkpoint commit failed ({commit_error}); Power reboot request failed ({reboot_error})"
            ),
            Self::BootPhaseFailed(error) => {
                write!(formatter, "PHASE_BOOT_COMPLETED dispatch failed: {error}")
            }
            Self::QueryRestartRegistrationFailed(error) => {
                write!(formatter, "QUERY_PACKAGE_RESTART registration failed: {error}")
            }
        }
    }
}

impl std::error::Error for BootFinalizationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CheckpointCommitAndRebootFailed { reboot_error, .. } => Some(reboot_error),
            Self::BootPhaseFailed(error) | Self::QueryRestartRegistrationFailed(error) => Some(error),
        }
    }
}

/// The one AMS-owned ordering gate between boot completion, vold commit and boot phase 1000.
///
/// Each caller retains its original dispatch. Both LocalService.finishBooting and WMS's
/// bootAnimationComplete enter synchronously; this creates no retry or extra thread.
pub struct ActivityManagerBootFinalization {
    checkpoint: Arc<dyn ActivityManagerCheckpointCommitEndpoint>,
    power: Arc<dyn ActivityManagerBootPowerEndpoint>,
    boot_phase: Arc<dyn ActivityManagerBootPhaseEndpoint>,
    query_restart_registration: Arc<dyn ActivityManagerQueryRestartRegistrationEndpoint>,
    query_restart_check: Arc<dyn ActivityManagerQueryRestartCheckEndpoint>,
    // The lifecycle creates this at AMS construction. It is the one mBootAnimationComplete/
    // mCallFinishBooting state, so WMS can report completion before optional effect edges attach.
    state: Arc<Mutex<BootFinalizationSnapshot>>,
}

impl ActivityManagerBootFinalization {
    /// Binds boot finalization to AMS's existing state and real owner endpoints.
    pub fn new(
        dependencies: ActivityManagerBootFinalizationDependencies,
        state: Arc<Mutex<BootFinalizationSnapshot>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            checkpoint: dependencies.checkpoint,
            power: dependencies.power,
            boot_phase: dependencies.boot_phase,
            query_restart_registration: dependencies.query_restart_registration,
            query_restart_check: dependencies.query_restart_check,
            state,
        })
    }

    /// AMS calls this when its `mBooting` transition requests `finishBooting()`.
    #[cfg(test)]
    pub fn request_finish_booting(&self) -> Result<BootFinalizationOutcome, BootFinalizationError> {
        let mut timing = crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag_and_trace_tag(
            "ActivityManagerTiming", 1 << 6).expect("fixture timing constructor");
        timing.trace_begin("FinishBooting").expect("fixture timing thread");
        self.finalize_if_ready(None, &mut timing)
    }

    // Partial-finalization fixture; production uses the complete AMS entry below.
    #[cfg(test)]
    pub fn boot_animation_complete(
        &self,
    ) -> Result<BootFinalizationOutcome, BootFinalizationError> {
        let call_finish = {
            let mut state = self.state();
            state.boot_animation_complete = true;
            state.finish_requested
        };
        if !call_finish { return Ok(BootFinalizationOutcome::WaitingForFinishRequest); }
        self.request_finish_booting()
    }

    /// Returns the latest serialized state without performing owner effects.
    pub fn snapshot(&self) -> BootFinalizationSnapshot {
        self.state().clone()
    }

    fn claim_finalization_locked(&self)
        -> Result<Option<BootFinalizationOutcome>, BootFinalizationError> {
            let mut state = self.state();
            if !state.boot_animation_complete {
                state.finish_requested = true;
                return Ok(Some(BootFinalizationOutcome::WaitingForBootAnimation));
            }
            // AMS.finishBooting clears mCallFinishBooting under its monitor before Context,
            // checkpoint and phase effects. A repeated WMS notification does not replay them.
            state.finish_requested = false;
            state.phase = BootFinalizationPhase::CommittingCheckpoint;
            state.last_failure = None;
            Ok(None)
    }

    fn finalize_if_ready(&self, owner: Option<&ProcessListAuthority>, timing: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog)
        -> Result<BootFinalizationOutcome, BootFinalizationError> {
        // Production uses AMS's original monitor only for the condition/claim transition.
        // Context registration, vold and SystemServiceManager execute after its release.
        let claim = match owner {
            Some(owner) => owner.with_activity_manager_monitor(|| self.claim_finalization_locked()),
            None => self.claim_finalization_locked(),
        }?;
        if let Some(outcome) = claim { return Ok(outcome); }

        // ZYGOTE_PROCESS.bootCompleted and VMRuntime.bootCompleted in API 34 only signal ART's
        // JIT after a zygote socket acknowledgement; no Android process-owner state is dropped.
        // The Context receiver, unlike that pure VM mechanism, is an observable registration.
        if let Err(error) = self.query_restart_registration.register_query_restart_receiver(
            Box::new(QueryPackageRestartReceiver(Arc::clone(&self.query_restart_check)))) {
            let mut state = self.state();
            state.phase = BootFinalizationPhase::QueryRestartRegistrationFailed;
            state.last_failure = Some(error.to_string());
            return Err(BootFinalizationError::QueryRestartRegistrationFailed(error));
        }

        // API-34 finishBooting does not clear calling identity before Context registration or
        // vold's checkpoint. WMS's in-process caller keeps system_server's identity.
        // AOSP keeps this observable marker for its checkpoint exception-handling CTS case.
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ActivityManager",
            "About to commit checkpoint");
        if let Err(commit_error) = self.checkpoint.commit_changes() {
            {
                let mut state = self.state();
                state.phase = BootFinalizationPhase::RequestingReboot;
                state.last_failure = Some(commit_error.to_string());
            }
            match self.power.reboot(CHECKPOINT_COMMIT_FAILED_REBOOT_REASON) {
                // PMS normally waits indefinitely. If the call returns, Java continues after
                // the catch block; a Native-only reboot outcome must not skip phase 1000.
                Ok(()) => {}
                Err(reboot_error) => {
                    // No boot-success state was published. A later explicit AMS owner event may
                    // retry after Power/vold restart; no hidden timer or retry thread is created.
                    let mut state = self.state();
                    state.phase = BootFinalizationPhase::WaitingForConditions;
                    state.last_failure = Some(format!(
                        "checkpoint commit failed ({commit_error}); Power reboot request failed ({reboot_error})"
                    ));
                    return Err(BootFinalizationError::CheckpointCommitAndRebootFailed {
                        commit_error,
                        reboot_error,
                    });
                }
            };
        }

        self.state().phase = BootFinalizationPhase::StartingBootCompletedPhase;
        match self.boot_phase.start_boot_completed_phase(timing) {
            Ok(()) => {
                let mut state = self.state();
                state.phase = BootFinalizationPhase::BootCompleted;
                state.last_failure = None;
                Ok(BootFinalizationOutcome::BootCompleted)
            }
            Err(error) => {
                // Record diagnostics only. A later explicit finishBooting call must reach the
                // same SystemServiceManager and its original strictly-increasing phase check,
                // rather than replaying a cached exception or reporting synthetic success.
                let mut state = self.state();
                state.phase = BootFinalizationPhase::BootPhaseFailed;
                state.last_failure = Some(error.to_string());
                Err(BootFinalizationError::BootPhaseFailed(error))
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, BootFinalizationSnapshot> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Narrow AMS callback retained by WindowManager's existing boot-animation owner.
///
/// WMS calls the same in-process AMS endpoint synchronously after enabling input dispatch.
/// The serialized lifecycle state retains any checkpoint, phase-1000 or held-start failure;
/// WMS observes it but does not become the owner of those effects.
pub trait ActivityManagerBootAnimationCompletionEndpoint: Send + Sync {
    /// Executes `bootAnimationComplete()` and any reached `finishBooting()` before returning to
    /// WindowManager. Only an actual remote IActivityManager transport may be caught as RemoteException.
    fn boot_animation_complete(&self) -> Result<(), ActivityManagerBootLifecycleError>;
    /// Same IActivityManager allocation's synchronous WMS Surface-memory caller.
    /// SYSTEM_UID checking precedes PID sampling; kill completion remains on AMS H.
    fn kill_pids_for_surface(&self, pids: &[i32], reason: Option<&str>, secure: bool)
        -> Result<bool, CallbackFailure>;
}

/// WindowManager-owned write-once attachment for its API-34 boot-animation completion callback.
///
/// SystemServer supplies the real in-process adapter. Failure to attach prevents construction of
/// the boot lifecycle, rather than treating a missing WindowManager edge as animation completion.
pub trait ActivityManagerBootAnimationCompletionRegistrar: Send + Sync {
    /// Installs the one WindowManager completion endpoint before AMS can regard that boot
    /// condition as live.
    fn attach_boot_animation_completion_endpoint(
        &self,
        endpoint: Arc<dyn ActivityManagerBootAnimationCompletionEndpoint>,
    ) -> Result<(), String>;
}

/// The exact published `DeviceIdleInternal` instance retained by AMS at `systemReady`.
///
/// No DeviceIdle operation is reached at this assignment boundary. Methods are added only when
/// the AMS runtime path first calls them; retaining this handle now prevents a host-owned boolean
/// or copied allowlist from standing in for LocalServices ownership.
pub use crate::native_activity_manager_runtime::device_idle::ActivityManagerDeviceIdle;

/// Observations of the entry, not an Android readiness authority.
/// No variant can publish `mSystemReady` or the shared `mProcessesReady` bit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityManagerSystemReadyPhase {
    /// No `ActivityManagerService.systemReady()` invocation has begun.
    Pending,
    /// The caller is executing the synchronous systemReady prefix; not a reentry gate.
    Running,
    /// The original synchronous tail returned. Diagnostic deferrals/boot completion are
    /// separate facts; this observation does not publish any Android readiness bit.
    Returned,
    /// The last attempt failed. Later invocations are not rejected by this observation.
    Failed,
}

/// One-shot state for the AOSP AMS post-phase-1000 tail, starting with mProcessesOnHold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeldProcessDrainPhase {
    /// Phase 1000 has not yet caused AMS to drain its ProcessList held-start list.
    Pending,
    /// One AMS main-Handler invocation owns the held-process drain.
    Draining,
    /// The held-start list and every reached synchronous finishBooting tail effect completed.
    Drained,
    /// Starting the held processes failed and the failure was retained.
    Failed,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct ActivityManagerRetrievedDebugSettings {
    debug_app: Option<String>,
    original_debug_app: Option<String>,
    wait_for_debugger: bool,
    original_wait_for_debugger: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ActivityManagerBootLifecycleState {
    retrieved_settings: ActivityManagerRetrievedDebugSettings,
    // AMS.sTheRealBuildSerial starts at Build.UNKNOWN; never a host-selected serial value.
    real_build_serial: String,
    system_ready_phase: ActivityManagerSystemReadyPhase,
    system_ready_failure: Option<String>,
    held_process_drain_phase: HeldProcessDrainPhase,
    held_processes_started: usize,
    finalization_failure: Option<BootFinalizationError>,
    held_process_drain_failure: Option<String>,
}

impl Default for ActivityManagerBootLifecycleState {
    fn default() -> Self {
        Self {
            retrieved_settings: ActivityManagerRetrievedDebugSettings::default(),
            real_build_serial: "unknown".to_owned(),
            system_ready_phase: ActivityManagerSystemReadyPhase::Pending,
            system_ready_failure: None,
            held_process_drain_phase: HeldProcessDrainPhase::Pending,
            held_processes_started: 0,
            finalization_failure: None,
            held_process_drain_failure: None,
        }
    }
}

/// Read-only diagnostics for AMS boot lifecycle and its reused finalization authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerBootLifecycleSnapshot {
    /// Original AMS serial lookup result; its presence does not assert Android readiness.
    pub real_build_serial: String,
    /// Current diagnostic observation, not a completion state.
    pub system_ready_phase: ActivityManagerSystemReadyPhase,
    /// Failure retained from a `systemReady()` attempt, if that phase entered `Failed`.
    pub system_ready_failure: Option<String>,
    /// Same AMS volatile mBooting field read by ActivityManagerInternal.
    pub booting: bool,
    /// Same AMS volatile mBooted field; false is not inferred from any phase marker.
    pub booted: bool,
    /// Snapshot of the separately attached checkpoint, reboot, and phase-1000 authority.
    /// `None` is valid before the AOSP path reaches `finishBooting` dependencies.
    pub finalization: Option<BootFinalizationSnapshot>,
    /// Current one-shot drain phase for AOSP's `mProcessesOnHold` equivalent.
    pub held_process_drain_phase: HeldProcessDrainPhase,
    /// Number of held processes ProcessList started when the drain completed.
    pub held_processes_started: usize,
    /// Failure retained from checkpoint/phase finalization, if one occurred.
    pub finalization_failure: Option<BootFinalizationError>,
    /// Failure retained from starting the ProcessList held-start list, if one occurred.
    pub held_process_drain_failure: Option<String>,
}

/// Finalization outcome plus the strictly-after-phase-1000 held-process drain result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivityManagerFinishBootingOutcome {
    /// Exact checkpoint/boot-animation/phase-1000 result from the finalization authority.
    pub finalization: BootFinalizationOutcome,
    /// Number of ProcessList held starts launched by the completed one-shot drain.
    pub held_processes_started: usize,
    /// Whether this invocation, rather than an earlier one, performed the held-process drain.
    pub drained_now: bool,
}

/// Failure from the single AMS boot-lifecycle facade.
#[derive(Clone, Debug)]
pub enum ActivityManagerBootLifecycleError {
    /// The component owner has not received all real external boot-owner attachments.
    NotAttached,
    /// The AMS component-owner attachment slot cannot be inspected safely.
    OwnerAttachmentPoisoned,
    /// `finishBooting` or the WindowManager callback arrived before its real owner edges attached.
    FinalizationNotAttached,
    /// `systemReady` was invoked outside SystemServer's existing main Looper thread.
    WrongSystemServerMainThread,
    /// `systemReady()` failed after entering its serialized transition.
    SystemReadyFailed(String),
    /// The original ATMS retrieveSettings prefix failed with its owned Throwable.
    RetrieveSettingsFailed(CallbackFailure),
    /// The original addApp/startPersistentApps invocation failed before booting/Home commits.
    PersistentStartupFailed(CallbackFailure),
    /// ATMS Home request failed with its original local callback carrier.
    StartHome(CallbackFailure),
    /// ATMS's post-Home system-ready dialog check failed with its original carrier.
    ShowSystemReadyDialogs(CallbackFailure),
    /// Original systemReady suffix failed with the same owner exception/carrier.
    SystemReadyTailFailed(CallbackFailure),
    /// The synchronous SystemServer callback failed with its original task exception.
    GoingCallback(SystemServerInitThreadPoolError),
    /// Original user-start callback/catch failure, retained beyond the AMS lock scope.
    UserStarting(SystemServerInitThreadPoolError),
    /// The checkpoint, reboot, or phase-1000 portion of boot finalization failed.
    Finalization(BootFinalizationError),
    /// ProcessList failed while draining the starts held until boot completion.
    HeldProcessDrainFailed(CallbackFailure),
    /// The actual post-phase-1000 AMS boot tail failed with its original producer carrier.
    PostBootFailed(CallbackFailure),
}

impl fmt::Display for ActivityManagerBootLifecycleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAttached => formatter
                .write_str("ActivityManager systemReady/finishBooting lifecycle is not attached"),
            Self::OwnerAttachmentPoisoned => formatter.write_str(
                "ActivityManager boot-lifecycle attachment state is poisoned; refusing to infer endpoint readiness",
            ),
            Self::FinalizationNotAttached => formatter.write_str(
                "ActivityManager finishBooting dependencies are not attached; real Storage checkpoint, Power reboot, SystemServiceManager phase-1000, and WindowManager boot-animation endpoints are required",
            ),
            Self::WrongSystemServerMainThread => formatter.write_str(
                "ActivityManager systemReady must run synchronously on SystemServer's main Looper",
            ),
            Self::SystemReadyFailed(error) => write!(formatter, "systemReady failed: {error}"),
            Self::RetrieveSettingsFailed(error) =>
                write!(formatter, "systemReady ATMS retrieveSettings failed: {error}"),
            Self::PersistentStartupFailed(error) => write!(formatter,
                "systemReady persistent application startup failed: {error}"),
            Self::StartHome(error) => write!(formatter, "systemReady Home request failed: {error}"),
            Self::ShowSystemReadyDialogs(error) =>
                write!(formatter, "systemReady ATMS dialog check failed: {error}"),
            Self::SystemReadyTailFailed(error) =>
                write!(formatter, "systemReady tail failed: {error}"),
            Self::GoingCallback(error) => write!(formatter, "systemReady callback failed: {error}"),
            Self::UserStarting(error) => write!(formatter, "systemReady user start failed: {error}"),
            Self::Finalization(error) => write!(formatter, "boot finalization failed: {error}"),
            Self::HeldProcessDrainFailed(error) => {
                write!(formatter, "held-process drain failed: {error}")
            }
            Self::PostBootFailed(error) => write!(formatter, "finishBooting tail failed: {error}"),
        }
    }
}

impl std::error::Error for ActivityManagerBootLifecycleError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::GoingCallback(error) | Self::UserStarting(error) => Some(error),
            Self::RetrieveSettingsFailed(error) | Self::StartHome(error) | Self::ShowSystemReadyDialogs(error)
                | Self::SystemReadyTailFailed(error) => Some(error),
            Self::HeldProcessDrainFailed(error) | Self::PostBootFailed(error)
                | Self::PersistentStartupFailed(error) => Some(error),
            Self::Finalization(error) => Some(error),
            _ => None,
        }
    }
}

impl ActivityManagerBootLifecycleError {
    /// Returns an original callback carrier without wrapping away its Throwable readout.
    /// Native lifecycle failures without such a carrier remain Native failures.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Finalization(BootFinalizationError::CheckpointCommitAndRebootFailed {
                reboot_error, .. }) => reboot_error,
            Self::Finalization(BootFinalizationError::BootPhaseFailed(cause)
                | BootFinalizationError::QueryRestartRegistrationFailed(cause))
                | Self::HeldProcessDrainFailed(cause)
                | Self::PostBootFailed(cause)
                | Self::SystemReadyTailFailed(cause)
                | Self::RetrieveSettingsFailed(cause)
                | Self::PersistentStartupFailed(cause) => cause,
            other => CallbackFailure::new(other),
        }
    }
}

/// The single AMS lifecycle facade retained by `ActivityManagerComponentOwner`.
///
/// API-34 `systemReady` runs synchronously on SystemServer's existing main Looper. Later
/// ATMS's Handler calls LocalService.finishBooting synchronously; WMS's local completion may
/// enter on its own thread and meets the same AMS monitor. This facade creates no thread and delegates
/// the one `mProcessesReady` bit and held-start list to the exact ProcessList authority.
pub struct ActivityManagerBootLifecycle {
    context: NativeApplicationContext,
    uri_grants: Option<Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
    settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
    settings_resources: Arc<dyn ActivityManagerSettingsResources>,
    compat: Arc<crate::native_platform_compat_runtime::CompatAuthority>,
    compat_settings: native_framework::native_content_settings_client::NativeCompatSettingsClient,
    content_service: Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
    target_sdk: i32,
    app_profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
    constants: Arc<ActivityManagerConstantsAuthority>,
    component_alias: Arc<super::owner::component_alias::ComponentAliasResolver>,
    activity_manager_main_handler: Handler,
    app_errors: crate::native_activity_manager_runtime::app_errors::AppErrorsAuthority,
    launch_observer: Arc<dyn crate::native_activity_task_manager::ActivityMetricsLaunchObserver>,
    provisioning: provisioning::DeviceProvisioningWatch,
    system_server_main_handler: Handler,
    local_device_idle_controller: Arc<ActivityManagerDeviceIdle>,
    device_idle: crate::native_activity_manager_runtime::device_idle::ActivityManagerDeviceIdleAuthority,
    activity_task_manager: Arc<ActivityTaskManagerAuthority>,
    users: Arc<UserControllerAuthority>,
    app_ops: Arc<dyn ActivityManagerAppOpsSystemReadyEndpoint>,
    battery_stats: Arc<dyn ActivityManagerBatteryStatsSystemReadyEndpoint>,
    system_user_boot: Arc<dyn ActivityManagerSystemUserBootEndpoint>,
    persistent_package: Arc<ActivityManagerPackageConsumer>,
    oom_adjuster: Arc<OomAdjusterAuthority>,
    boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    app_exit_info: AppExitInfoAuthority,
    app_restriction: Arc<crate::native_activity_manager_runtime::app_restriction_controller::AppRestrictionController>,
    device_config: native_device_config_system_server::SystemServerDeviceConfig,
    processes: ProcessListAuthority,
    // Existing core-recovery profile, scoped only to the two authorized unlock APP starts.
    defer_non_core_persistent_unlock_for_core_diagnostic: AtomicBool,
    post_boot_failure: Mutex<Option<CallbackFailure>>,
    finalization_state: Arc<Mutex<BootFinalizationSnapshot>>,
    finalization: Mutex<Option<Arc<ActivityManagerBootFinalization>>>,
    state: Mutex<ActivityManagerBootLifecycleState>,
}

impl ActivityManagerBootLifecycle {
    pub(crate) fn new(
        system_server_main_handler: &Handler,
        dependencies: ActivityManagerSystemReadyDependencies,
        app_exit_info: AppExitInfoAuthority,
        processes: ProcessListAuthority,
    ) -> Arc<Self> {
        let ActivityManagerSystemReadyDependencies {
            context,
            uri_grants,
            settings_resources, compat, compat_settings, app_errors,
            app_profiler, constants, component_alias, activity_manager_main_handler,
            settings, content_service, target_sdk,
            local_device_idle_controller,
            device_idle,
            activity_task_manager,
            users,
            app_ops,
            battery_stats,
            system_user_boot,
            persistent_package,
            oom_adjuster,
            boot_flags,
            app_restriction,
            device_config,
        } = dependencies;
        Arc::new(Self {
            context,
            uri_grants,
            settings: settings.clone(), settings_resources, compat, compat_settings, app_errors,
            content_service: content_service.clone(), target_sdk, app_profiler: app_profiler.clone(),
            constants, component_alias, activity_manager_main_handler,
            launch_observer: Arc::new(ActivityManagerLaunchObserver(app_profiler)),
            provisioning: provisioning::DeviceProvisioningWatch::new(
                settings, content_service, system_server_main_handler, target_sdk),
            system_server_main_handler: system_server_main_handler.clone(),
            local_device_idle_controller,
            device_idle,
            activity_task_manager,
            users,
            app_ops,
            battery_stats,
            system_user_boot,
            persistent_package,
            oom_adjuster,
            boot_flags,
            app_exit_info,
            app_restriction,
            device_config,
            processes,
            defer_non_core_persistent_unlock_for_core_diagnostic: AtomicBool::new(false),
            post_boot_failure: Mutex::new(None),
            finalization_state: Arc::new(Mutex::new(BootFinalizationSnapshot::default())),
            finalization: Mutex::new(None),
            state: Mutex::new(ActivityManagerBootLifecycleState::default()),
        })
    }

    /// Installs WMS's real synchronous callback as soon as WMS exists. Neither Power nor the
    /// query-restart effect is consumed when bootAnimationComplete only records its early flag.
    pub fn attach_boot_animation_completion(
        self: &Arc<Self>,
        boot_animation: Arc<dyn ActivityManagerBootAnimationCompletionRegistrar>,
    ) -> Result<(), String> {
        let endpoint: Arc<dyn ActivityManagerBootAnimationCompletionEndpoint> =
            Arc::new(SynchronousBootAnimationCompletionEndpoint {
                lifecycle: Arc::downgrade(self),
            });
        boot_animation
            .attach_boot_animation_completion_endpoint(endpoint)
            .map_err(|error| {
                format!("WindowManager boot-animation endpoint attachment failed: {error}")
            })
    }

    /// Late-attaches only the real effects reached once both original boot conditions hold.
    /// The single AMS-owned condition state already exists from construction, so an earlier WMS
    /// completion is neither lost nor made dependent on these not-yet-consumed service edges.
    pub fn attach_finalization(
        self: &Arc<Self>,
        dependencies: ActivityManagerBootFinalizationDependencies,
    ) -> Result<(), String> {
        let mut slot = self
            .finalization
            .lock()
            .map_err(|_| "ActivityManager boot-finalization attachment lock is poisoned")?;
        if slot.is_some() {
            return Err("ActivityManager boot finalization is already attached".to_owned());
        }
        let finalization = ActivityManagerBootFinalization::new(
            dependencies, Arc::clone(&self.finalization_state));
        *slot = Some(finalization);
        Ok(())
    }

    /// Runs the reached systemReady path on SystemServer's original caller thread.
    /// Returning does not bypass any explicit diagnostic deferral or imply finishBooting.
    pub fn system_ready(
        self: &Arc<Self>,
        system_service_manager: &mut SystemServiceManager,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<(), ActivityManagerBootLifecycleError> {
        self.system_ready_with_profile(system_service_manager, false, true, None, t)
    }

    /// User-authorized core recovery probe only. This is not normal AMS readiness and does not
    /// imply normal boot or minimum-set acceptance for explicitly deferred services.
    pub fn system_ready_core_recovery_diagnostic(
        self: &Arc<Self>,
        system_service_manager: &mut SystemServiceManager,
        user_boot_integration: bool,
        going_callback: &mut dyn FnMut(&mut SystemServiceManager, &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog)
            -> Result<(), SystemServerInitThreadPoolError>,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<(), ActivityManagerBootLifecycleError> {
        // Original main caller chooses this profile before user-unlock work can be posted.
        // BroadcastQueue does not control persistent APP selection or own this configuration.
        self.defer_non_core_persistent_unlock_for_core_diagnostic.store(true, Ordering::Release);
        self.system_ready_with_profile(system_service_manager, true,
            user_boot_integration, Some(going_callback), t)
    }

    fn system_ready_with_profile(
        self: &Arc<Self>,
        system_service_manager: &mut SystemServiceManager,
        core_recovery_diagnostic: bool,
        user_boot_integration: bool,
        going_callback: Option<&mut dyn FnMut(&mut SystemServiceManager, &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog)
            -> Result<(), SystemServerInitThreadPoolError>>,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<(), ActivityManagerBootLifecycleError> {
        t.trace_begin("PhaseActivityManagerReady")
            .map_err(ActivityManagerBootLifecycleError::SystemReadyTailFailed)?;
        self.ensure_system_server_main_thread()?;
        // API-34 invokes this before inspecting mSystemReady, so repeated systemReady calls also
        // refresh SystemServiceManager's cached UserManagerInternal authority.
        system_service_manager.pre_system_ready();
        let mut going_callback = going_callback;
        let mut repeated = false;
        let mut callback_failure = None;
        let mut timing_failure = None;
        let mut controller_failure = None;
        // Retain the actual timing exception through the legacy String diagnostic prefix.
        // A trace end is explicit at its original normal location, never a blanket finally.
        macro_rules! timing {
            ($effect:expr) => {
                $effect.map_err(|failure| {
                    let diagnostic = failure.to_string();
                    timing_failure = Some(failure);
                    diagnostic
                })?
            };
        }
        let controllers = self.processes.with_activity_manager_monitor(|| {
            // Original mSystemReady early return runs goingCallback under this same monitor,
            // after preSystemReady, even if an earlier attempt failed after the flag committed.
            if self.boot_flags.is_system_ready() {
                repeated = true;
                if let Some(callback) = going_callback.take() {
                    if let Err(error) = callback(system_service_manager, t) {
                        let diagnostic = error.to_string();
                        callback_failure = Some(error);
                        return Err(diagnostic);
                    }
                }
                timing!(t.trace_end()); // PhaseActivityManagerReady
                return Ok(());
            }
            // These are observations, not an extra one-shot gate. AOSP does not return an
            // invented InProgress result or permanently latch a previous controller failure.
            self.state().system_ready_phase = ActivityManagerSystemReadyPhase::Running;
            timing!(t.trace_begin("controllersReady"));
            self.system_ready_controller_prefix(core_recovery_diagnostic, &mut controller_failure)?;
            timing!(t.trace_end());
            Ok(())
        });
        if repeated {
            if let Some(error) = callback_failure {
                return Err(ActivityManagerBootLifecycleError::GoingCallback(error));
            }
            if let Some(failure) = timing_failure {
                return Err(ActivityManagerBootLifecycleError::SystemReadyTailFailed(failure));
            }
            let mut state = self.state();
            state.system_ready_phase = ActivityManagerSystemReadyPhase::Returned;
            state.system_ready_failure = None;
            return Ok(());
        }
        // Original getSerial is outside the AMS monitor and catches only RemoteException.
        // No diagnostic exemption applies to this call or its permission/subscription path.
        let mut user_start_failure = None;
        let mut home_failure = None;
        let mut dialog_failure = None;
        let mut persistent_start_failure = None;
        let mut tail_failure = None;
        let mut retrieve_settings_failure = None;
        let result: Result<(), String> = controllers.and_then(|()| {
            match crate::native_device_identifiers_policy_client::get_serial() {
                Ok(serial) => {
                    self.state().real_build_serial = serial;
                    if core_recovery_diagnostic {
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                            "CORE RECOVERY DIAGNOSTIC: original DeviceIdentifiers getSerial returned; AMS readiness remains unfinished");
                    }
                }
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {},
                Err(error) => return Err(format!("AMS getSerial: {error}")),
            }
            timing!(t.trace_begin("killProcesses"));
            self.processes.complete_pre_ready_process_cleanup()?;
            timing!(t.trace_end());
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ActivityManager", "System now ready");
            unsafe {
                native_activity_manager_log_boot_progress_ams_ready(
                    native_framework::native_handler_runtime::uptime_millis() as i64);
            }
            timing!(t.trace_begin("updateTopComponentForFactoryTest"));
            self.activity_task_manager.update_top_component_for_factory_test()
                .map_err(|error| error.to_string())?;
            timing!(t.trace_end());
            timing!(t.trace_begin("registerActivityLaunchObserver"));
            let observer_enqueued = self.activity_task_manager.launch_observer_registry()
                .register(self.launch_observer.clone()).map_err(|error| error.to_string())?;
            timing!(t.trace_end());
            timing!(t.trace_begin("watchDeviceProvisioning"));
            self.provisioning.watch()?;
            timing!(t.trace_end());
            if core_recovery_diagnostic {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("CORE RECOVERY DIAGNOSTIC: launch observer registration queued={observer_enqueued}; original watchDeviceProvisioning returned"));
            }
            timing!(t.trace_begin("retrieveSettings"));
            self.retrieve_settings(&mut retrieve_settings_failure)?;
            timing!(t.trace_end());
            if core_recovery_diagnostic {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    "CORE RECOVERY DIAGNOSTIC: original ATMS and AMS retrieveSettings returned");
            }
            timing!(t.trace_begin("Ugm.onSystemReady"));
            self.uri_grants.as_ref().ok_or_else(|| "UriGrantsManagerInternal is null".to_owned())?
                .on_system_ready().map_err(|error| error.to_string())?;
            timing!(t.trace_end());
            if core_recovery_diagnostic {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    "CORE RECOVERY DIAGNOSTIC: original UGM.onSystemReady returned");
            }
            timing!(t.trace_begin("updateForceBackgroundCheck"));
            if let Some(power) = power_manager_internal::PowerManagerInternal::get() {
                power.register_low_power_mode_observer(12,
                    Arc::new(ForceBackgroundCheckListener(self.processes.clone())))
                    .map_err(|error| error.to_string())?;
                let state = power.get_low_power_state(12).map_err(|error| error.to_string())?;
                self.processes.update_force_background_check(state.battery_saver_enabled)?;
                if core_recovery_diagnostic {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("CORE RECOVERY DIAGNOSTIC: original FORCE_BACKGROUND_CHECK listener registered and policy applied={}", state.battery_saver_enabled));
                }
            } else {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                    "PowerManagerInternal not found.", None);
            }
            timing!(t.trace_end());
            if let Some(callback) = going_callback.take() {
                if let Err(error) = callback(system_service_manager, t) {
                    let diagnostic = error.to_string();
                    callback_failure = Some(error);
                    return Err(diagnostic);
                }
            }
            // AOSP intentionally samples current user only after goingCallback: other services
            // may have started a different user during that callback. The system-user BOOTING
            // placeholder does not pass the subsequent isSystemUserStarted check.
            timing!(t.trace_begin("getCurrentUser"));
            let current_user_id = self.users.current_and_target_user_ids().0;
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("Current user:{current_user_id}"));
            if current_user_id != 0 && !self.users.is_system_user_started() {
                return Err(format!(
                    "System user not started while current user is:{current_user_id}"));
            }
            timing!(t.trace_end());
            timing!(t.trace_begin("ActivityManagerStartApps"));
            self.battery_stats.on_system_ready();
            let user_name = current_user_id.to_string();
            // BatteryStats.HistoryItem.EVENT_USER_RUNNING_START/FOREGROUND_START.
            self.battery_stats.note_event(0x8007, &user_name, current_user_id)?;
            self.battery_stats.note_event(0x8008, &user_name, current_user_id)?;
            // UserController.onSystemUserStarting delegates to these two existing owners in
            // order; headless mode omits both, without inventing a separate readiness bit.
            if !self.system_user_boot.headless_system_user_mode()? {
                if let Err(error) = system_service_manager.on_user_starting(t, 0) {
                    let diagnostic = error.to_string();
                    user_start_failure = Some(error.into_init_task_error());
                    return Err(diagnostic);
                }
                self.system_user_boot.on_system_user_visibility_changed(true)?;
            }
            self.processes.with_activity_manager_monitor(|| {
                timing!(t.trace_begin("startPersistentApps"));
                if core_recovery_diagnostic && !user_boot_integration {
                    // The user-authorized core recovery profile excludes installed persistent
                    // APP images such as NetworkStack. Do not create partial ProcessRecords or
                    // unstop packages for an APP whose Native artifact is not in this profile.
                    // Normal SystemServer still executes the original call at this exact slot.
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                        "CORE RECOVERY DIAGNOSTIC: startPersistentApps explicitly deferred; persistent APP launch, normal boot and minimum-set acceptance remain incomplete");
                } else if let Err(failure) = self.start_persistent_apps(0x0008_0000, core_recovery_diagnostic) {
                    let diagnostic = failure.to_string();
                    persistent_start_failure = Some(failure);
                    return Err(diagnostic);
                }
                timing!(t.trace_end());
                // The original volatile write follows startPersistentApps under this same AMS
                // monitor (or its explicit diagnostic deferral). It is not readiness.
                self.boot_flags.set_booting(true);
                if native_framework::native_system_properties::get_boolean("ro.system_user_home_needed", false)
                    .map_err(|error| error.to_string())? {
                    timing!(t.trace_begin("enableHomeActivity"));
                    // PackageManager.setComponentEnabledSetting for SystemUserHomeActivity is a
                    // separate original Package owner effect, before ATMS Home.
                    return Err("AMS enableHomeActivity Package component toggle is unfinished".to_owned());
                }
                if current_user_id == 0 && !self.system_user_boot.headless_system_user_mode()? {
                    timing!(t.trace_begin("startHomeOnAllDisplays"));
                    #[cfg(target_os = "android")]
                    if let Err(error) = self.activity_task_manager
                        .start_home_on_all_displays(current_user_id, "systemReady") {
                        let diagnostic = error.to_string();
                        home_failure = Some(error);
                        return Err(diagnostic);
                    }
                    #[cfg(not(target_os = "android"))]
                    return Err("ATMS Home start has no host-process owner".to_owned());
                    timing!(t.trace_end());
                }
                timing!(t.trace_begin("showSystemReadyErrorDialogs"));
                #[cfg(target_os = "android")]
                if let Err(error) = self.activity_task_manager
                    .show_system_ready_error_dialogs_if_needed() {
                    let diagnostic = error.to_string();
                    dialog_failure = Some(error);
                    return Err(diagnostic);
                }
                timing!(t.trace_end());
                if let Err(failure) = self.run_system_ready_tail(current_user_id, t) {
                    let diagnostic = failure.to_string();
                    // Release callbacks reside in services, not in any supplying APP image.
                    tail_failure = Some(failure);
                    return Err(diagnostic);
                }
                Ok(())
            })
        });
        let error = match result {
            Ok(()) => {
                let mut state = self.state();
                state.system_ready_phase = ActivityManagerSystemReadyPhase::Returned;
                state.system_ready_failure = None;
                return Ok(());
            }
            Err(error) => error,
        };
        let mut state = self.state();
        state.system_ready_phase = ActivityManagerSystemReadyPhase::Failed;
        state.system_ready_failure = Some(error.clone());
        if let Some(callback_failure) = callback_failure {
            return Err(ActivityManagerBootLifecycleError::GoingCallback(callback_failure));
        }
        if let Some(failure) = user_start_failure {
            return Err(ActivityManagerBootLifecycleError::UserStarting(failure));
        }
        if let Some(failure) = retrieve_settings_failure {
            return Err(ActivityManagerBootLifecycleError::RetrieveSettingsFailed(failure));
        }
        if let Some(failure) = home_failure {
            return Err(ActivityManagerBootLifecycleError::StartHome(failure));
        }
        if let Some(failure) = dialog_failure {
            return Err(ActivityManagerBootLifecycleError::ShowSystemReadyDialogs(failure));
        }
        if let Some(failure) = persistent_start_failure {
            return Err(ActivityManagerBootLifecycleError::PersistentStartupFailed(failure));
        }
        if let Some(failure) = tail_failure.or(timing_failure).or(controller_failure) {
            return Err(ActivityManagerBootLifecycleError::SystemReadyTailFailed(failure));
        }
        Err(ActivityManagerBootLifecycleError::SystemReadyFailed(error))
    }

    fn run_system_ready_tail(self: &Arc<Self>, current_user_id: i32,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog)
        -> Result<(), CallbackFailure> {
        let is_booting_system_user = current_user_id == 0;
        if is_booting_system_user {
            t.trace_begin("sendUserStartBroadcast")?;
            {
            let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            let broadcasts = self.users.send_user_started_broadcast(current_user_id,
                caller.calling_uid(), caller.calling_pid()).and_then(|()|
                self.users.send_user_starting_broadcast(current_user_id,
                    caller.calling_uid(), caller.calling_pid()));
            if let Err(failure) = broadcasts {
                // Original catch(Throwable) reports the real original cause. Native invariant
                // failures without an Android Throwable are not guessed from diagnostics.
                let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&failure)
                    else { return Err(failure); };
                unsafe { native_framework::native_log_wtf::wtf_exception(
                    native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                    "Failed sending first user broadcasts", cause) }
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            }
            }
            t.trace_end()?;
        } else {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!(
                    "Not sending multi-user broadcasts for non-system user {current_user_id}"));
        }
        // Still under the original AMS monitor; no new Handler or deferred Home resume.
        t.trace_begin("resumeTopActivities")?;
        self.activity_task_manager.resume_top_activities(false)?;
        t.trace_end()?;
        if is_booting_system_user {
            t.trace_begin("sendUserSwitchBroadcasts")?;
            self.users.send_user_switch_broadcasts(-1, current_user_id)?;
            t.trace_end()?;
        }
        t.trace_begin("setBinderProxies")?;
        use native_framework::native_binder_internal as binder_internal;
        binder_internal::set_binder_proxy_count_watermarks(6000, 5500)
            .map_err(CallbackFailure::new)?;
        binder_internal::set_binder_proxy_count_enabled(true).map_err(CallbackFailure::new)?;
        binder_internal::set_binder_proxy_count_callback(self.clone(),
            &self.activity_manager_main_handler).map_err(CallbackFailure::new)?;
        t.trace_end()?; // setBinderProxies
        t.trace_end()?; // ActivityManagerStartApps
        t.trace_begin("componentAlias")?;
        self.component_alias.on_system_ready(self.constants.component_alias_enabled_by_config(),
            self.constants.component_alias_overrides())?;
        t.trace_end()?; // componentAlias
        t.trace_end()?; // PhaseActivityManagerReady
        Ok(())
    }

    /// UserController calls this after transitioning the user to RUNNING_UNLOCKED and before
    /// installing encryption-unaware providers or broadcasting ACTION_USER_UNLOCKED.
    pub fn start_persistent_apps_for_unlock(
        &self,
        match_flags: u32,
    ) -> Result<(), CallbackFailure> {
        self.processes.with_activity_manager_monitor(|| self.start_persistent_apps(match_flags,
            self.defer_non_core_persistent_unlock_for_core_diagnostic.load(Ordering::Acquire)))
    }

    fn start_persistent_apps(&self, match_flags: u32, core_recovery_diagnostic: bool)
        -> Result<(), CallbackFailure> {
        if !matches!(match_flags, 0x0008_0000 | 0x0004_0000) {
            return Err(persistent_native_failure(format!(
                "unsupported persistent ApplicationInfo match flags {match_flags:#x}")));
        }
        // API-34 startPersistentApps checks the AMS constructor's FactoryTest mode before even
        // querying Package. `ro.factorytest` is read-only for this SystemServer lifetime.
        if native_framework::native_factory_test::get_mode()?
            == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
            return Ok(());
        }
        let calling_uid = i32::try_from(binder::ThreadState::get_calling_uid())
            .map_err(|error| persistent_native_failure(format!(
                "AMS persistent Package caller UID: {error}")))?;
        // STOCK_PM_FLAGS (GET_SHARED_LIBRARY_FILES) plus the caller's original direct-Boot bit.
        let applications = self.persistent_package
            .get_persistent_applications(0x0000_0400 | match_flags, calling_uid)
            .map_err(persistent_native_failure)?;
        for info in applications {
            if info.package_name == "android" { continue; }
            // Only the explicit core-recovery profile defers these independently-owned
            // persistent APPs. ONS/NFC keep their already-authorized unlock boundary; the
            // five direct-boot-aware APPs are the separately authorized diagnostic scope.
            // PMS selection and order remain original. Never select this by absent artifact,
            // shared process or UID; retire each named metadata entry before any
            // ProcessRecord/OOM/UsageStats/unstop/start side effect.
            if core_recovery_diagnostic && info.uid / 100_000 == 0
                && (matches!(info.package_name.as_str(),
                    "com.android.networkstack" | "com.android.se" | "com.android.phone"
                    | "com.android.cellbroadcastservice" | "com.android.networkstack.tethering")
                    || match_flags == 0x0004_0000
                        && matches!(info.package_name.as_str(), "com.android.ons" | "com.android.nfc"))
            {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("CORE RECOVERY DIAGNOSTIC: persistent APP deferred user0 package={} process={} uid={} matchFlags={match_flags:#x}; no ProcessRecord/OOM/UsageStats/unstop/start; normal APP remains unfinished",
                        info.package_name, info.process_name, info.uid));
                continue;
            }
            let key = ProcessKey::new(info.process_name.clone(), info.uid);
            if self.processes.snapshot(&key).is_none() {
                // getProcessesForUid is a second, later Package snapshot. Even when it returns
                // null, retain that absence with the earlier ApplicationInfo for start/retry.
                let process_info = self.persistent_package
                    .get_persistent_process_info(info.uid, &info.process_name)
                    .map_err(persistent_native_failure)?;
                let persistent = info.uid / 100_000 == 0
                    && info.application_info_flags.public & 0x9 == 0x9;
                let creation = ProcessRecordCreationInfo {
                    key: key.clone(),
                    application_info_flags: info.application_info_flags,
                    start_uid: info.uid,
                    package_uid: info.uid,
                    package_name: info.package_name.clone(),
                    application_code_path: info.application_code_path.clone(),
                    application_label_fields: info.application_label_fields.clone(),
                    user_id: info.uid / 100_000,
                    target_sdk_version: info.target_sdk_version,
                    long_version_code: Some(info.long_version_code),
                    debuggable: info.application_info_flags.public & 0x2 != 0,
                    profileable_from_shell: info.application_info_flags.private & (1 << 23) != 0,
                    persistent,
                    isolated: false,
                    sdk_sandbox: false,
                };
                let application: Arc<dyn ProcessPersistentApplicationSource> =
                    Arc::new(RetainedPersistentApplication {
                        package: Arc::clone(&self.persistent_package),
                        info: info.clone(), process_info,
                    });
                let (app, created) = self.processes
                    .get_or_create_persistent_application_record(
                        creation, info.package_generation, application)
                    .map_err(crate::native_activity_manager_runtime::process::ProcessStartError::into_callback_failure)?;
                if created {
                    // Original addAppLocked6928 targets this same new r with PROCESS_BEGIN;
                    // only the live QUICK false gate in OomAdjuster may choose a full pass.
                    self.oom_adjuster.update_target_typed(&app.retained_service_reference()?, 11)?;
                }
            }
            let user_id = i32::try_from(info.uid / 100_000)
                .map_err(|error| persistent_native_failure(format!(
                    "persistent app user ID: {error}")))?;
            UsageStatsInternal::get()
                .ok_or_else(|| persistent_native_failure(
                    "UsageStatsManagerInternal LocalService is not published".to_owned()))?
                .report_event(&info.package_name, user_id, 31).map_err(persistent_native_failure)?;
            // getPersistentApplications cannot return an SDK sandbox ApplicationInfo. The
            // original addAppLocked skips this operation only for its separate sandbox path.
            match PersistentPackageUnstop::set_package_stopped_state_for_ams(
                &*self.persistent_package, &info.package_name, false, user_id) {
                Ok(()) => (),
                Err(error) => {
                    let failure = error.into_callback_failure();
                    if !native_framework::native_throwable_sdk::has_catch_membership(&failure,
                        native_framework::native_throwable_sdk::CatchMembership::IllegalArgument) {
                        return Err(failure);
                    }
                    let mut message: Vec<u16> = format!("Failed trying to unstop package {}: ",
                        info.package_name).to_utf16_vec();
                    message.extend(native_framework::native_throwable_sdk::callback_failure_to_string(&failure)?);
                    native_framework::native_log_println::println_buffer(
                        native_framework::native_log_output::SYSTEM, 5,
                        &"ActivityManager".to_utf16_vec(), &message);
                }
            }
            // ProcessList owns the one original RuntimeException catch/forceStop. The
            // completed StartFailed result is the original ignored false/null outcome;
            // another typed failure must not be reclassified, logged or recovered twice.
            let _ = self.processes.start_persistent_application_record(&key, info.application_info_flags)
                .map_err(crate::native_activity_manager_runtime::process::ProcessStartError::into_callback_failure)?;
            self.processes.note_persistent_hosting_component(&key)
                .map_err(crate::native_activity_manager_runtime::process::ProcessStartError::into_callback_failure)?;
        }
        Ok(())
    }

    fn retrieve_settings(&self, atms_failure: &mut Option<CallbackFailure>) -> Result<(), String> {
        if let Err(failure) = self.activity_task_manager.retrieve_settings() {
            // Existing String state is diagnostic only. The synchronous lifecycle
            // return/ingress retains the same original producer Throwable below.
            let diagnostic = failure.to_string();
            *atms_failure = Some(failure);
            return Err(diagnostic);
        }
        let debug_app = self.settings.debug_app()?;
        let wait_for_debugger = self.settings.wait_for_debugger()?;
        let always_finish_activities = self.settings.always_finish_activities()?;
        // HiddenApiSettings only drives ART reflection/hidden-API enforcement and VM sampling.
        // PlatformCompat is Android behavior policy and MUST retain its original observer.
        self.compat.register_content_observer(self.compat_settings.clone(),
            self.content_service.clone(), &self.system_server_main_handler, self.target_sdk)?;
        self.app_profiler.retrieve_settings(&self.device_config, &self.system_server_main_handler)?;
        self.processes.with_activity_manager_monitor(|| -> Result<(), String> {
            self.state().retrieved_settings = ActivityManagerRetrievedDebugSettings {
                original_debug_app: debug_app.clone(), debug_app,
                original_wait_for_debugger: wait_for_debugger, wait_for_debugger,
            };
            self.processes.shared_state().set_always_finish_activities(always_finish_activities);
            let user_switch_ui_enabled = !self.settings_resources.custom_user_switch_ui()?;
            let max_running_users = self.settings_resources.max_running_users()?;
            let delay_user_data_locking = self.settings_resources.delay_user_data_locking()?;
            self.users.set_initial_config(user_switch_ui_enabled, max_running_users, delay_user_data_locking);
            Ok(())
        })?;
        self.app_errors.load_apps_not_reporting_crashes_from_config(
            Some(&self.settings_resources.apps_not_reporting_crashes()?));
        Ok(())
    }

    /// Returns AMS's current values under its original monitor, not a second Settings cache.
    pub fn retrieved_settings(&self) -> ActivityManagerRetrievedSettings {
        self.processes.with_activity_manager_monitor(|| {
            let settings = self.state().retrieved_settings.clone();
            ActivityManagerRetrievedSettings {
                debug_app: settings.debug_app, original_debug_app: settings.original_debug_app,
                wait_for_debugger: settings.wait_for_debugger,
                original_wait_for_debugger: settings.original_wait_for_debugger,
                always_finish_activities: self.processes.shared_state().always_finish_activities(),
            }
        })
    }

    /// Runs the original synchronous `finishBooting()` on the caller's thread.
    pub fn request_finish_booting(
        &self,
    ) -> Result<ActivityManagerFinishBootingOutcome, ActivityManagerBootLifecycleError> {
        let mut timing = crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag_and_trace_tag(
            "ActivityManagerTiming", 1 << 6)
            .map_err(ActivityManagerBootLifecycleError::PostBootFailed)?;
        timing.trace_begin("FinishBooting")
            .map_err(ActivityManagerBootLifecycleError::PostBootFailed)?;
        let animation_complete = self.processes.with_activity_manager_monitor(|| {
            let mut state = self.finalization_state.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.finish_requested = !state.boot_animation_complete;
            state.boot_animation_complete
        });
        if !animation_complete {
            // AOSP returns here without a traceEnd; this is not a finally scope.
            return self.drain_after_boot_completion(
                BootFinalizationOutcome::WaitingForBootAnimation, &mut timing);
        }
        let outcome = self.finalization()?
            .finalize_if_ready(Some(&self.processes), &mut timing)
            .map_err(|error| self.retain_finalization_failure(error))?;
        self.clear_finalization_failure();
        self.drain_after_boot_completion(outcome, &mut timing)
    }

    /// Runs WMS's synchronous bootAnimationComplete on its original calling thread.
    pub fn boot_animation_complete(
        &self,
    ) -> Result<ActivityManagerFinishBootingOutcome, ActivityManagerBootLifecycleError> {
        let finish_requested = self.processes.with_activity_manager_monitor(|| {
            let mut state = self.finalization_state.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.boot_animation_complete = true;
            state.finish_requested
        });
        if !finish_requested {
            return Ok(ActivityManagerFinishBootingOutcome {
                finalization: BootFinalizationOutcome::WaitingForFinishRequest,
                held_processes_started: self.state().held_processes_started,
                drained_now: false,
            });
        }
        // Original calls finishBooting synchronously, including its timing construction.
        self.request_finish_booting()
    }

    /// Returns diagnostics copied from AMS lifecycle state and the separately locked finalization
    /// authority without replaying any boot effect.
    pub fn snapshot(&self) -> ActivityManagerBootLifecycleSnapshot {
        let state = self.state().clone();
        ActivityManagerBootLifecycleSnapshot {
            real_build_serial: state.real_build_serial,
            system_ready_phase: state.system_ready_phase,
            system_ready_failure: state.system_ready_failure,
            booting: self.boot_flags.is_booting(),
            booted: self.boot_flags.is_booted(),
            finalization: self
                .finalization
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_ref()
                .map(|finalization| finalization.snapshot()),
            held_process_drain_phase: state.held_process_drain_phase,
            held_processes_started: state.held_processes_started,
            finalization_failure: state.finalization_failure,
            held_process_drain_failure: state.held_process_drain_failure,
        }
    }

    fn system_ready_controller_prefix(&self, defer_app_restriction: bool,
        original_failure: &mut Option<CallbackFailure>) -> Result<(), String> {
        // Original mLocalDeviceIdleController assignment precedes ATMS/UserController.
        // Early temporary grants retain their original null-controller branch until here.
        self.device_idle.set_local_device_idle_controller(
            self.local_device_idle_controller.clone());
        self.activity_task_manager.on_system_ready().map_err(|error| {
            // The String is existing phase diagnostics only. Return this SAME
            // unchecked failure via SystemReadyTailFailed after the AMS prefix.
            let diagnostic = error.to_string();
            if let crate::native_activity_task_manager::ActivityTaskManagerSystemReadyError::Original(failure) = error {
                *original_failure = Some(failure);
            }
            diagnostic
        })?;
        self.users.on_system_ready()?;
        self.app_ops.system_ready()?;
        self.app_exit_info
            .on_system_ready()
            .map_err(|error| error.to_string())?;
        if defer_app_restriction {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                "CORE RECOVERY DIAGNOSTIC: AppRestrictionController.onSystemReady explicitly deferred; normal Android readiness remains unfinished");
        } else {
            self.app_restriction.on_system_ready(&self.device_config)?;
        }
        self.boot_flags.set_system_ready(true);
        // Serial lookup, PID selection/removal, mProcessesReady and goingCallback follow this
        // controller sequence. None of those effects may be skipped to return Ready.
        Ok(())
    }

    fn drain_after_boot_completion(
        &self,
        outcome: BootFinalizationOutcome,
        timing: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<ActivityManagerFinishBootingOutcome, ActivityManagerBootLifecycleError> {
        if !matches!(
            outcome,
            BootFinalizationOutcome::BootCompleted
        ) {
            return Ok(ActivityManagerFinishBootingOutcome {
                finalization: outcome,
                held_processes_started: self.state().held_processes_started,
                drained_now: false,
            });
        }

        // Diagnostic phase never replaces the original AMS monitor or gates owner effects.
        self.state().held_process_drain_phase = HeldProcessDrainPhase::Draining;

        let completed = self.processes.with_activity_manager_monitor(|| {
            let started = self.processes.start_processes_on_hold()
                .map_err(ActivityManagerBootLifecycleError::HeldProcessDrainFailed)?;
            if native_framework::native_factory_test::get_mode().map_err(ActivityManagerBootLifecycleError::PostBootFailed)?
                == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
                return Ok((started, false));
            }
            self.run_finish_booting_tail()
                .map_err(ActivityManagerBootLifecycleError::PostBootFailed)?;
            Ok((started, true))
        });
        let completed: Result<usize, ActivityManagerBootLifecycleError> =
            completed.and_then(|(started, show_notifications)| {
            if show_notifications {
                self.run_finish_booting_notifications()
                    .map_err(ActivityManagerBootLifecycleError::PostBootFailed)?;
                // The factory-test early return and any earlier failure omit this original tail.
                timing.trace_end().map_err(ActivityManagerBootLifecycleError::PostBootFailed)?;
            }
            Ok(started)
        });
        match completed {
            Ok(started) => {
                let mut state = self.state();
                state.held_process_drain_phase = HeldProcessDrainPhase::Drained;
                state.held_processes_started = started;
                state.held_process_drain_failure = None;
                Ok(ActivityManagerFinishBootingOutcome {
                    finalization: outcome,
                    held_processes_started: started,
                    drained_now: true,
                })
            }
            Err(error) => {
                let mut state = self.state();
                state.held_process_drain_phase = HeldProcessDrainPhase::Failed;
                state.held_process_drain_failure = Some(error.to_string());
                if let ActivityManagerBootLifecycleError::HeldProcessDrainFailed(cause)
                    | ActivityManagerBootLifecycleError::PostBootFailed(cause) = &error {
                    *self.post_boot_failure.lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cause.clone());
                }
                Err(error)
            }
        }
    }

    fn run_finish_booting_tail(&self) -> Result<(), CallbackFailure> {
        fn unsupported(message: &'static str) -> CallbackFailure {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
        }
        // The MainHandler message is enqueued under AMS monitor; a quit queue's false send
        // remains ignored exactly as Handler.sendMessageDelayed in the original call.
        self.constants.schedule_excessive_power_check()?;
        // InitProperties is sampled before sys.boot_completed=1, since init clears this bit
        // after that property is written. No synthetic userspace-reboot result is emitted.
        if native_framework::native_system_properties::get_boolean("sys.init.userspace_reboot.in_progress", false)
            .map_err(CallbackFailure::new)? {
            return Err(unsupported("UserspaceRebootLogger.noteUserspaceRebootSuccess is unfinished"));
        }
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("sys.boot_completed", "1")
            .map_err(CallbackFailure::new)?;
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("dev.bootcomplete", "1")
            .map_err(CallbackFailure::new)?;
        let result_to: Arc<dyn BroadcastLocalResultReceiver> = Arc::new(BootPssResultReceiver {
            processes: self.processes.clone(), profiler: Arc::clone(&self.app_profiler),
        });
        self.users.on_boot_complete(result_to)?;
        // UserspaceRebootLogger.shouldLogUserspaceRebootEvent evaluates support first, then
        // the should-log property. Its true branch requires the separate logger/Storage effect.
        if native_framework::native_system_properties::get_boolean("init.userspace_reboot.is_supported", false)
            .map_err(CallbackFailure::new)?
            && native_framework::native_system_properties::get_boolean(
                "persist.sys.userspace_reboot.log.should_log", false)
                .map_err(CallbackFailure::new)?
            && self.users.current_user_id() == 0 {
            return Err(unsupported("UserspaceRebootLogger.logEventAsync is unfinished"));
        }
        self.users.schedule_start_profiles()?;
        // The notification branches are after AMS monitor release in Java. They are evaluated
        // by `run_finish_booting_notifications` after this synchronous locked prefix.
        Ok(())
    }

    fn run_finish_booting_notifications(&self) -> Result<(), CallbackFailure> {
        // Both notification methods are reached after leaving synchronized(AMS). Preserve
        // their original property-read order.
        if native_framework::native_system_properties::get("init.svc.console")
            .map_err(CallbackFailure::new)? == "running" {
            pre_boot_notification::show_console_notification(&self.context)?;
        }
        let bootctl = native_framework::native_system_properties::get("arm64.memtag.bootctl")
            .map_err(CallbackFailure::new)?;
        if bootctl.split(',').any(|token| token == "memtag") {
            return Ok(());
        }
        if !native_framework::native_system_properties::get_boolean(
            "ro.arm64.memtag.bootctl_supported", false).map_err(CallbackFailure::new)?
            || !self.compat.supports_memory_tagging() {
            return Ok(());
        }
        pre_boot_notification::show_mte_override_notification(&self.context)
    }

    fn ensure_system_server_main_thread(&self) -> Result<(), ActivityManagerBootLifecycleError> {
        if self.system_server_main_handler.is_current_thread() {
            Ok(())
        } else {
            Err(ActivityManagerBootLifecycleError::WrongSystemServerMainThread)
        }
    }

    fn finalization(
        &self,
    ) -> Result<Arc<ActivityManagerBootFinalization>, ActivityManagerBootLifecycleError> {
        self.finalization
            .lock()
            .map_err(|_| ActivityManagerBootLifecycleError::OwnerAttachmentPoisoned)?
            .clone()
            .ok_or(ActivityManagerBootLifecycleError::FinalizationNotAttached)
    }

    fn retain_finalization_failure(
        &self,
        error: BootFinalizationError,
    ) -> ActivityManagerBootLifecycleError {
        // This is diagnostics, not a second finalization latch. The reused finalization authority
        // distinguishes a terminal phase-1000 failure from an explicit retry after a failed
        // checkpoint/reboot request.
        self.state().finalization_failure = Some(error.clone());
        ActivityManagerBootLifecycleError::Finalization(error)
    }

    fn clear_finalization_failure(&self) {
        self.state().finalization_failure = None;
    }

    fn state(&self) -> MutexGuard<'_, ActivityManagerBootLifecycleState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct SynchronousBootAnimationCompletionEndpoint {
    lifecycle: std::sync::Weak<ActivityManagerBootLifecycle>,
}

impl ActivityManagerBootAnimationCompletionEndpoint for SynchronousBootAnimationCompletionEndpoint {
    fn kill_pids_for_surface(&self, pids: &[i32], reason: Option<&str>, secure: bool)
        -> Result<bool, CallbackFailure> {
        if native_framework::native_binder_process::calling_uid() != 1000 {
            return Err(native_throwable_sdk::security_message(Some(
                &"killPids only available to the system".to_utf16_vec())));
        }
        let lifecycle = self.lifecycle.upgrade().ok_or_else(|| CallbackFailure::new(
            ActivityManagerBootLifecycleError::NotAttached))?;
        lifecycle.processes.kill_pids_for_surface(pids, reason, secure)
    }
    fn boot_animation_complete(&self) -> Result<(), ActivityManagerBootLifecycleError> {
        let lifecycle = self
            .lifecycle
            .upgrade()
            .ok_or(ActivityManagerBootLifecycleError::NotAttached)?;
        lifecycle.boot_animation_complete().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{HandlerExecutor, HandlerThread, THREAD_PRIORITY_DEFAULT};
    use std::collections::VecDeque;
    use std::sync::mpsc;

    #[derive(Default)]
    struct Calls {
        order: Mutex<Vec<String>>,
        commit_results: Mutex<VecDeque<Result<(), String>>>,
        reboot_results: Mutex<VecDeque<Result<(), String>>>,
        phase_results: Mutex<VecDeque<Result<(), CallbackFailure>>>,
    }

    impl ActivityManagerCheckpointCommitEndpoint for Calls {
        fn commit_changes(&self) -> Result<(), CallbackFailure> {
            self.order.lock().unwrap().push("commit".to_owned());
            self.commit_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(())).map_err(|message| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, message)))
        }
    }

    impl ActivityManagerBootPowerEndpoint for Calls {
        fn reboot(&self, reason: &str) -> Result<(), CallbackFailure> {
            self.order.lock().unwrap().push(format!("reboot:{reason}"));
            self.reboot_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(())).map_err(|message| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, message)))
        }
    }

    impl ActivityManagerBootPhaseEndpoint for Calls {
        fn start_boot_completed_phase(&self, _timing: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog) -> Result<(), CallbackFailure> {
            self.order.lock().unwrap().push("phase:1000".to_owned());
            self.phase_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(()))
        }
    }

    impl ActivityManagerQueryRestartRegistrationEndpoint for Calls {
        fn register_query_restart_receiver(&self, _receiver: Box<dyn NativeBroadcastReceiver>)
            -> Result<(), CallbackFailure> {
            self.order.lock().unwrap().push("query-restart:register".to_owned());
            Ok(())
        }
    }

    impl ActivityManagerQueryRestartCheckEndpoint for Calls {
        fn query_force_stop(&self, _package_name: Option<&str>)
            -> Result<bool, CallbackFailure> { Ok(false) }
    }

    fn owner(calls: Arc<Calls>) -> (HandlerThread, Arc<ActivityManagerBootFinalization>) {
        let thread = HandlerThread::start("ActivityManager", THREAD_PRIORITY_DEFAULT).unwrap();
        let checkpoint: Arc<dyn ActivityManagerCheckpointCommitEndpoint> = calls.clone();
        let power: Arc<dyn ActivityManagerBootPowerEndpoint> = calls.clone();
        let query_restart_registration: Arc<dyn ActivityManagerQueryRestartRegistrationEndpoint> =
            calls.clone();
        let query_restart_check: Arc<dyn ActivityManagerQueryRestartCheckEndpoint> = calls.clone();
        let boot_phase: Arc<dyn ActivityManagerBootPhaseEndpoint> = calls;
        let owner = ActivityManagerBootFinalization::new(
            ActivityManagerBootFinalizationDependencies {
                checkpoint,
                power,
                boot_phase,
                query_restart_registration,
                query_restart_check,
            },
            Arc::new(Mutex::new(BootFinalizationSnapshot::default())),
        );
        (thread, owner)
    }

    fn on_handler<T: Send + 'static>(
        thread: &HandlerThread,
        operation: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let executor = HandlerExecutor::new(&thread.thread_handler().unwrap());
        let (sender, receiver) = mpsc::sync_channel(1);
        executor
            .execute(move || sender.send(operation()).unwrap())
            .unwrap();
        receiver.recv().unwrap()
    }

    #[test]
    fn commit_precedes_boot_phase_and_repeated_animation_does_not_reenter() {
        let calls = Arc::new(Calls::default());
        let (thread, owner) = owner(calls.clone());
        let finish = owner.clone();
        assert_eq!(
            on_handler(&thread, move || finish.request_finish_booting().unwrap()),
            BootFinalizationOutcome::WaitingForBootAnimation
        );
        assert!(calls.order.lock().unwrap().is_empty());
        let animation = owner.clone();
        assert_eq!(
            on_handler(&thread, move || animation
                .boot_animation_complete()
                .unwrap()),
            BootFinalizationOutcome::BootCompleted
        );
        let repeated = owner.clone();
        assert_eq!(
            on_handler(&thread, move || repeated.boot_animation_complete().unwrap()),
            BootFinalizationOutcome::WaitingForFinishRequest
        );
        assert_eq!(
            calls.order.lock().unwrap().as_slice(),
            ["query-restart:register", "commit", "phase:1000"]
        );
        thread.quit(false).unwrap();
        thread.join().unwrap().unwrap();
    }

    #[test]
    fn commit_failure_requests_fixed_reboot_and_continues_if_it_returns() {
        let calls = Arc::new(Calls::default());
        calls
            .commit_results
            .lock()
            .unwrap()
            .push_back(Err("DEAD_OBJECT".to_owned()));
        let (thread, owner) = owner(calls.clone());
        let finish = owner.clone();
        on_handler(&thread, move || finish.request_finish_booting().unwrap());
        let animation = owner.clone();
        assert_eq!(
            on_handler(&thread, move || animation
                .boot_animation_complete()
                .unwrap()),
            BootFinalizationOutcome::BootCompleted
        );
        assert_eq!(
            calls.order.lock().unwrap().as_slice(),
            ["query-restart:register", "commit", "reboot:Checkpoint commit failed", "phase:1000"]
        );
        assert_eq!(
            owner.snapshot().phase,
            BootFinalizationPhase::BootCompleted
        );
        thread.quit(false).unwrap();
        thread.join().unwrap().unwrap();
    }

    #[test]
    fn failed_reboot_dispatch_can_retry_only_from_an_explicit_owner_event() {
        let calls = Arc::new(Calls::default());
        calls
            .commit_results
            .lock()
            .unwrap()
            .extend([Err("vold died".to_owned()), Ok(())]);
        calls
            .reboot_results
            .lock()
            .unwrap()
            .push_back(Err("Power not ready".to_owned()));
        let (thread, owner) = owner(calls.clone());
        let animation = owner.clone();
        assert_eq!(
            on_handler(&thread, move || animation
                .boot_animation_complete()
                .unwrap()),
            BootFinalizationOutcome::WaitingForFinishRequest
        );
        let first = owner.clone();
        let error = on_handler(&thread, move || first.request_finish_booting().unwrap_err());
        assert!(matches!(
            error,
            BootFinalizationError::CheckpointCommitAndRebootFailed { .. }
        ));
        assert_eq!(
            owner.snapshot().phase,
            BootFinalizationPhase::WaitingForConditions
        );
        let retry = owner.clone();
        assert_eq!(
            on_handler(&thread, move || retry.request_finish_booting().unwrap()),
            BootFinalizationOutcome::BootCompleted
        );
        assert_eq!(
            calls.order.lock().unwrap().as_slice(),
            [
                "query-restart:register",
                "commit",
                "reboot:Checkpoint commit failed",
                "query-restart:register",
                "commit",
                "phase:1000"
            ]
        );
        thread.quit(false).unwrap();
        thread.join().unwrap().unwrap();
    }

    #[test]
    fn explicit_finish_reentry_reaches_the_original_phase_owner() {
        let calls = Arc::new(Calls::default());
        let phase_failure = CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "staged lifecycle failed"));
        calls
            .phase_results
            .lock()
            .unwrap()
            .push_back(Err(phase_failure.clone()));
        let (thread, owner) = owner(calls.clone());
        let finish = owner.clone();
        on_handler(&thread, move || finish.request_finish_booting().unwrap());
        let animation = owner.clone();
        let error = on_handler(&thread, move || {
            animation.boot_animation_complete().unwrap_err()
        });
        assert_eq!(
            error,
            BootFinalizationError::BootPhaseFailed(phase_failure)
        );
        let repeated_phase_failure = CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Next phase must be larger than previous"));
        calls.phase_results.lock().unwrap().push_back(Err(repeated_phase_failure.clone()));
        let repeated = owner.clone();
        assert_eq!(
            on_handler(&thread, move || repeated.request_finish_booting()),
            Err(BootFinalizationError::BootPhaseFailed(repeated_phase_failure))
        );
        assert_eq!(
            calls.order.lock().unwrap().as_slice(),
            ["query-restart:register", "commit", "phase:1000",
             "query-restart:register", "commit", "phase:1000"]
        );
        thread.quit(false).unwrap();
        thread.join().unwrap().unwrap();
    }

    #[test]
    fn finish_request_can_arrive_off_the_ams_handler() {
        let calls = Arc::new(Calls::default());
        let (thread, owner) = owner(calls.clone());
        assert_eq!(
            owner.request_finish_booting(),
            Ok(BootFinalizationOutcome::WaitingForBootAnimation)
        );
        assert!(owner.snapshot().finish_requested);
        assert!(calls.order.lock().unwrap().is_empty());
        thread.quit(false).unwrap();
        thread.join().unwrap().unwrap();
    }

}
