// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/rollback/Rollback.java
// Copyright (C) 2018 The Android Open Source Project

//! Production `system_server` composition for Android 14's Rollback owner.
//!
//! This module creates only the two HandlerThreads owned by the AOSP rollback implementation:
//! `RollbackManagerServiceHandler` and `RollbackPackageHealthObserver`.  Every business
//! dependency stays in its original owner and is injected through the narrow traits in
//! [`crate::runtime`].  ServiceManager publication and cross-owner callback registration remain
//! explicit host phase actions.

use crate::runtime::{
    HealthEvent, PreparedRollbackCommit, RollbackAppDataEffects, RollbackClockConfig,
    RollbackDiagnostics, RollbackEffects, RollbackEnvironment, RollbackHealthEffects,
    RollbackHealthDiagnosticsEffects, RollbackHealthEnvironment, RollbackPackageInstallerEffects,
    RollbackPackageState, RollbackRuntime, RollbackScheduler, RollbackSecurityEffects,
    RollbackStorageCredentialState, StorageCredentialProjection,
};
use crate::state::{CommitPlan, DataOperation, InstallSession, InstalledPackage, VersionedPackage};
use crate::health::RollbackHealthObserver;
use crate::health_diagnostics::log_watchdog_event;
use crate::persistence::RollbackStore;
use crate::binder_service::NativeRollbackManagerService;
use binder::Strong;
use native_handler_runtime::{
    Handler, HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_DEFAULT,
};
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackManager::INativeRollbackManager;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Watchdog-owned registration boundary for the exact RollbackManager Handler.
pub trait RollbackThreadWatchdog: Send + Sync {
    fn monitor(&self, handler: Handler, timeout_millis: i64) -> Result<(), String>;
}

/// Mandatory production dependencies.  No field has an empty or deferred fallback.
pub struct NativeRollbackSystemServerDependencies {
    /// Root corresponding to Android's `/data`.
    pub data_root: PathBuf,
    pub clock_config: Arc<dyn RollbackClockConfig>,
    pub package_state: Arc<dyn RollbackPackageState>,
    /// Storage-owned atomic credential projection; this is not a User lifecycle adapter.
    pub storage_credentials: Arc<dyn RollbackStorageCredentialState>,
    pub health_environment: Arc<dyn RollbackHealthEnvironment>,
    pub security: Arc<dyn RollbackSecurityEffects>,
    pub package_installer: Arc<dyn RollbackPackageInstallerEffects>,
    pub app_data: Arc<dyn RollbackAppDataEffects>,
    pub health_effects: Arc<dyn RollbackHealthEffects>,
    pub diagnostics: Arc<dyn RollbackDiagnostics>,
    /// The process Watchdog which monitors `RollbackManagerServiceHandler` for ten minutes.
    pub watchdog: Arc<dyn RollbackThreadWatchdog>,
}

struct ProductionEnvironment {
    clock: Arc<dyn RollbackClockConfig>,
    package: Arc<dyn RollbackPackageState>,
    storage: Arc<dyn RollbackStorageCredentialState>,
    health: Arc<dyn RollbackHealthEnvironment>,
}

impl RollbackClockConfig for ProductionEnvironment {
    fn wall_clock_millis(&self) -> i64 {
        self.clock.wall_clock_millis()
    }
    fn elapsed_realtime_millis(&self) -> i64 {
        self.clock.elapsed_realtime_millis()
    }
    fn is_device_upgrading(&self) -> bool {
        self.clock.is_device_upgrading()
    }
    fn is_system_server_restart(&self) -> bool {
        self.clock.is_system_server_restart()
    }
    fn rollback_lifetime_millis(&self) -> i64 {
        self.clock.rollback_lifetime_millis()
    }
    fn is_rollback_test(&self) -> bool {
        self.clock.is_rollback_test()
    }
}

impl RollbackPackageState for ProductionEnvironment {
    fn session(&self, session_id: i32) -> Result<Option<InstallSession>, String> {
        self.package.session(session_id)
    }
    fn installed_package(&self, package_name: &str) -> Result<Option<InstalledPackage>, String> {
        self.package.installed_package(package_name)
    }
    fn installer_has_permission(
        &self,
        installer_package: &str,
        permission: &str,
    ) -> Result<bool, String> {
        self.package
            .installer_has_permission(installer_package, permission)
    }
    fn rollback_allowed(&self, package_name: &str) -> Result<bool, String> {
        self.package.rollback_allowed(package_name)
    }
    fn extension_versions(&self) -> Result<std::collections::BTreeMap<i32, i32>, String> {
        self.package.extension_versions()
    }
    fn extension_reduction_violates(
        &self,
        rollback_versions: &std::collections::BTreeMap<i32, i32>,
    ) -> Result<bool, String> {
        self.package.extension_reduction_violates(rollback_versions)
    }
    fn resolve_installer(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        self.package.resolve_installer(package_name, user_id)
    }
}

impl RollbackStorageCredentialState for ProductionEnvironment {
    fn credential_projections(
        &self,
        user_ids: &[i32],
    ) -> Result<Vec<StorageCredentialProjection>, String> {
        self.storage.credential_projections(user_ids)
    }

    fn require_credential_projections_current(
        &self,
        projections: &[StorageCredentialProjection],
    ) -> Result<(), String> {
        self.storage
            .require_credential_projections_current(projections)
    }
}

impl RollbackHealthEnvironment for ProductionEnvironment {
    fn is_persistent_system_app(&self, package_name: &str) -> Result<bool, String> {
        self.health.is_persistent_system_app(package_name)
    }
    fn automatic_rollback_denied(&self, package: &VersionedPackage) -> Result<bool, String> {
        self.health.automatic_rollback_denied(package)
    }
    fn health_logging_package(
        &self,
        failed_package: &VersionedPackage,
    ) -> Result<Option<VersionedPackage>, String> {
        self.health.health_logging_package(failed_package)
    }
    fn failing_native_process(&self) -> String {
        self.health.failing_native_process()
    }
}

struct ProductionEffects {
    security: Arc<dyn RollbackSecurityEffects>,
    package_installer: Arc<dyn RollbackPackageInstallerEffects>,
    app_data: Arc<dyn RollbackAppDataEffects>,
    health: Arc<dyn RollbackHealthEffects>,
    diagnostics: Arc<dyn RollbackDiagnostics>,
}

impl RollbackSecurityEffects for ProductionEffects {
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.security.has_permission(uid, pid, permission)
    }
    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String> {
        self.security.check_package(uid, package_name)
    }
}

impl RollbackPackageInstallerEffects for ProductionEffects {
    fn prepare_commit(&self, plan: CommitPlan) -> Result<Box<dyn PreparedRollbackCommit>, String> {
        self.package_installer.prepare_commit(plan)
    }
    fn reset_device_config(&self, package_names: &[String]) {
        self.package_installer.reset_device_config(package_names)
    }
    fn finish_package_install(&self, token: i32) {
        self.package_installer.finish_package_install(token)
    }
    fn broadcast_rollback_committed(&self) {
        self.package_installer.broadcast_rollback_committed()
    }
}

impl RollbackAppDataEffects for ProductionEffects {
    fn snapshot_apk_data(&self, operation: &DataOperation) -> Result<bool, String> {
        self.app_data.snapshot_apk_data(operation)
    }
    fn snapshot_apex_ce_data(
        &self,
        user_id: i32,
        rollback_id: i32,
        package_name: &str,
    ) -> Result<bool, String> {
        self.app_data
            .snapshot_apex_ce_data(user_id, rollback_id, package_name)
    }
    fn restore_apk_data(&self, operation: &DataOperation) -> Result<(), String> {
        self.app_data.restore_apk_data(operation)
    }
    fn clear_apk_data(&self, operation: &DataOperation) -> Result<(), String> {
        self.app_data.clear_apk_data(operation)
    }
    fn restore_apex_ce_data(&self, user_id: i32, rollback_id: i32, package_name: &str) {
        self.app_data
            .restore_apex_ce_data(user_id, rollback_id, package_name)
    }
    fn destroy_app_snapshot(&self, operation: &DataOperation) -> Result<(), String> {
        self.app_data.destroy_app_snapshot(operation)
    }
    fn destroy_apex_de_snapshots(&self, rollback_id: i32) -> Result<(), String> {
        self.app_data.destroy_apex_de_snapshots(rollback_id)
    }
    fn destroy_apex_ce_snapshots(&self, user_id: i32, rollback_id: i32) -> Result<(), String> {
        self.app_data
            .destroy_apex_ce_snapshots(user_id, rollback_id)
    }
    fn destroy_apex_ce_snapshots_not_specified(
        &self,
        user_id: i32,
        rollback_ids: &[i32],
    ) -> Result<(), String> {
        self.app_data
            .destroy_apex_ce_snapshots_not_specified(user_id, rollback_ids)
    }
    fn destroy_apk_ce_snapshots_not_specified(
        &self,
        user_id: i32,
        rollback_ids: &[i32],
    ) -> Result<(), String> {
        self.app_data
            .destroy_apk_ce_snapshots_not_specified(user_id, rollback_ids)
    }
}

impl RollbackHealthEffects for ProductionEffects {
    fn start_observing_health(&self, packages: &[String], duration_millis: i64) {
        self.health
            .start_observing_health(packages, duration_millis)
    }
    fn schedule_native_crash_poll(&self) {
        self.health.schedule_native_crash_poll()
    }
    fn reboot_for_staged_rollback(&self) {
        self.health.reboot_for_staged_rollback()
    }
    fn package_watchdog_dump_lines(&self) -> Vec<String> {
        self.health.package_watchdog_dump_lines()
    }
}

impl RollbackHealthDiagnosticsEffects for ProductionEffects {
    fn log_health_event(
        &self,
        logging_package: Option<&VersionedPackage>,
        event: HealthEvent,
        reason: i32,
        failing_package_or_process: &str,
    ) {
        if let Err(error) =
            log_watchdog_event(logging_package, event, reason, failing_package_or_process)
        {
            self.diagnostics.diagnostic(&error);
        }
    }
}

impl RollbackDiagnostics for ProductionEffects {
    fn diagnostic(&self, message: &str) {
        self.diagnostics.diagnostic(message)
    }
}

/// Complete Binder object which is deliberately not registered by this crate.
pub struct NativeRollbackUnpublishedBinders {
    /// Register exactly once under [`crate::ROLLBACK_SERVICE_NAME`].
    pub rollback: Strong<dyn INativeRollbackManager>,
}

/// Complete unpublished Rollback owner plus its owner-specific local consumers.
pub struct NativeRollbackSystemServerComposition {
    pub owner: NativeRollbackOwner,
    pub package_installer: NativeRollbackPackageInstallerAdapter,
    pub package: NativeRollbackPackageAdapter,
    pub user: NativeRollbackUserAdapter,
    pub watchdog: NativeRollbackHealthAdapter,
    pub time_config: NativeRollbackTimeConfigAdapter,
}

#[derive(Default)]
struct Lifecycle {
    binder_released: bool,
    published: bool,
    package_installer_attached: bool,
    package_attached: bool,
    user_attached: bool,
    watchdog_attached: bool,
    time_change_attached: bool,
    device_config_attached: bool,
    boot_completed_attempted: bool,
    shutdown: bool,
}

fn lock_lifecycle(lifecycle: &Arc<Mutex<Lifecycle>>) -> Result<MutexGuard<'_, Lifecycle>, String> {
    lifecycle
        .lock()
        .map_err(|_| "Rollback system_server lifecycle gate is poisoned".to_owned())
}

struct RollbackTask(Option<Box<dyn FnOnce() + Send>>);

struct RollbackTaskDispatcher;

impl TypedEventDispatcher<RollbackTask> for RollbackTaskDispatcher {
    fn dispatch(&self, mut event: RollbackTask) {
        if let Some(task) = event.0.take() {
            task();
        }
    }
}

struct HandlerRollbackScheduler {
    handler: Handler,
    tasks: TypedHandler<RollbackTask>,
    watchdog: Option<Arc<dyn RollbackThreadWatchdog>>,
}

impl HandlerRollbackScheduler {
    fn new(handler: Handler, watchdog: Option<Arc<dyn RollbackThreadWatchdog>>) -> Self {
        let tasks = handler.typed(Arc::new(RollbackTaskDispatcher));
        Self {
            handler,
            tasks,
            watchdog,
        }
    }

    fn send(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.tasks
            .send(RollbackTask(Some(task)), MessageOptions::default())
            .map_err(|error| format!("Rollback Handler rejected task: {error}"))
    }
}

impl RollbackScheduler for HandlerRollbackScheduler {
    fn monitor_with_system_watchdog(&self, timeout_millis: i64) -> Result<(), String> {
        let watchdog = self
            .watchdog
            .as_ref()
            .ok_or_else(|| "Rollback owner Handler has no Watchdog registration".to_owned())?;
        watchdog.monitor(self.handler.clone(), timeout_millis)
    }

    fn run(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        if self.handler.is_current_thread() {
            return Err(
                "Rollback synchronous external call attempted on its owner Handler".to_owned(),
            );
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        self.send(Box::new(move || {
            task();
            let _ = sender.send(());
        }))?;
        receiver
            .recv()
            .map_err(|_| "Rollback Handler exited before completing synchronous work".to_owned())
    }

    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.send(task)
    }

    fn post_delayed(
        &self,
        delay_millis: i64,
        task: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        let delay = u64::try_from(delay_millis.max(0))
            .map_err(|_| "Rollback delay is outside the uptime range".to_owned())?;
        self.tasks
            .send_delayed(RollbackTask(Some(task)), delay, MessageOptions::default())
            .map_err(|error| format!("Rollback Handler rejected delayed task: {error}"))
    }

    fn block(&self, millis: i64) -> Result<(), String> {
        if !self.handler.is_current_thread() {
            return Err("Rollback test block attempted outside its owner Handler".to_owned());
        }
        if millis > 0 {
            let millis = u64::try_from(millis)
                .map_err(|_| "Rollback block duration is outside the supported range".to_owned())?;
            std::thread::sleep(Duration::from_millis(millis));
        }
        Ok(())
    }
}

/// Lifecycle owner for the exact two AOSP Rollback HandlerThreads.
pub struct NativeRollbackOwner {
    runtime: Arc<RollbackRuntime>,
    unpublished_binder: Option<Strong<dyn INativeRollbackManager>>,
    manager_thread: Option<HandlerThread>,
    health_thread: Option<HandlerThread>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackOwner {
    /// Constructs one complete Rollback authority and returns its Binder unpublished.
    pub fn compose_for_system_server(
        dependencies: NativeRollbackSystemServerDependencies,
    ) -> Result<NativeRollbackSystemServerComposition, String> {
        let NativeRollbackSystemServerDependencies {
            data_root,
            clock_config,
            package_state,
            storage_credentials,
            health_environment,
            security,
            package_installer,
            app_data,
            health_effects,
            diagnostics,
            watchdog,
        } = dependencies;
        // RollbackPackageHealthObserver is constructed before RollbackManagerServiceImpl creates
        // its own HandlerThread in API 34.
        let health_thread =
            HandlerThread::start("RollbackPackageHealthObserver", THREAD_PRIORITY_DEFAULT)
                .map_err(|error| format!("start RollbackPackageHealthObserver: {error}"))?;
        let health = match RollbackHealthObserver::new(
            &data_root,
            clock_config.is_system_server_restart(),
        ) {
            Ok(health) => Arc::new(health),
            Err(error) => {
                stop_thread(health_thread);
                return Err(format!("construct RollbackPackageHealthObserver: {error}"));
            }
        };
        let manager_thread =
            match HandlerThread::start("RollbackManagerServiceHandler", THREAD_PRIORITY_DEFAULT) {
                Ok(thread) => thread,
                Err(error) => {
                    stop_thread(health_thread);
                    return Err(format!("start RollbackManagerServiceHandler: {error}"));
                }
            };

        let scheduler: Arc<dyn RollbackScheduler> = Arc::new(HandlerRollbackScheduler::new(
            manager_thread.create_handler(false, false),
            Some(watchdog),
        ));
        let health_scheduler: Arc<dyn RollbackScheduler> = Arc::new(HandlerRollbackScheduler::new(
            health_thread.create_handler(false, false),
            None,
        ));
        let environment: Arc<dyn RollbackEnvironment> = Arc::new(ProductionEnvironment {
            clock: clock_config,
            package: package_state,
            storage: storage_credentials,
            health: health_environment,
        });
        let effects: Arc<dyn RollbackEffects> = Arc::new(ProductionEffects {
            security,
            package_installer,
            app_data,
            health: health_effects,
            diagnostics,
        });
        let store = Arc::new(RollbackStore::for_data_root(&data_root));
        let service = match NativeRollbackManagerService::from_store(
            store,
            scheduler,
            health_scheduler,
            environment,
            effects,
            health,
        ) {
            Ok(service) => service,
            Err(error) => {
                stop_thread(health_thread);
                stop_thread(manager_thread);
                return Err(format!("construct Rollback owner: {error}"));
            }
        };
        let runtime = service.local_runtime();
        let binder = service.into_binder();
        let lifecycle = Arc::new(Mutex::new(Lifecycle::default()));
        let owner = Self {
            runtime: runtime.clone(),
            unpublished_binder: Some(binder),
            manager_thread: Some(manager_thread),
            health_thread: Some(health_thread),
            lifecycle: lifecycle.clone(),
        };
        Ok(NativeRollbackSystemServerComposition {
            owner,
            package_installer: NativeRollbackPackageInstallerAdapter::new(
                runtime.clone(),
                lifecycle.clone(),
            ),
            package: NativeRollbackPackageAdapter::new(runtime.clone(), lifecycle.clone()),
            user: NativeRollbackUserAdapter::new(runtime.clone(), lifecycle.clone()),
            watchdog: NativeRollbackHealthAdapter::new(runtime.clone(), lifecycle.clone()),
            time_config: NativeRollbackTimeConfigAdapter::new(runtime, lifecycle),
        })
    }

    /// Releases the unique Binder only after every API-34 `onStart()` registration has completed.
    /// The phase-1000 DeviceConfig listener is deliberately not a publication dependency.
    pub fn release_binders_for_publication(
        &mut self,
    ) -> Result<NativeRollbackUnpublishedBinders, String> {
        let mut state = lock_lifecycle(&self.lifecycle)?;
        if state.shutdown {
            return Err("Rollback shutdown has begun".to_owned());
        }
        if state.boot_completed_attempted {
            return Err("Rollback Binder released after bootCompleted".to_owned());
        }
        if state.binder_released {
            return Err("Rollback Binder was released more than once".to_owned());
        }
        let mut missing = Vec::new();
        if !state.package_installer_attached {
            missing.push("PackageInstaller callbacks");
        }
        if !state.package_attached {
            missing.push("Package lifecycle callbacks");
        }
        if !state.user_attached {
            missing.push("User lifecycle callbacks");
        }
        if !state.watchdog_attached {
            missing.push("PackageWatchdog observer");
        }
        if !state.time_change_attached {
            missing.push("time-change receiver");
        }
        if !missing.is_empty() {
            return Err(format!(
                "Rollback Binder release missing mandatory onStart wiring: {}",
                missing.join(", ")
            ));
        }
        let rollback = self
            .unpublished_binder
            .take()
            .ok_or_else(|| "Rollback unpublished Binder is absent".to_owned())?;
        state.binder_released = true;
        Ok(NativeRollbackUnpublishedBinders { rollback })
    }

    /// Acknowledges successful publication of the exact Binder returned above as `rollback`.
    pub fn publication_complete(&self) -> Result<(), String> {
        let mut state = lock_lifecycle(&self.lifecycle)?;
        if state.shutdown {
            return Err("Rollback shutdown has begun".to_owned());
        }
        if !state.binder_released {
            return Err("Rollback publication completed before Binder release".to_owned());
        }
        if state.boot_completed_attempted {
            return Err("Rollback Binder publication completed after bootCompleted".to_owned());
        }
        if state.published {
            return Err("Rollback Binder publication was completed more than once".to_owned());
        }
        state.published = true;
        Ok(())
    }

    pub fn mark_package_installer_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.package_installer_attached,
            "PackageInstaller callbacks",
        )
    }

    pub fn mark_package_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.package_attached,
            "Package lifecycle callbacks",
        )
    }

    pub fn mark_user_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.user_attached,
            "User lifecycle callbacks",
        )
    }

    pub fn mark_watchdog_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.watchdog_attached,
            "PackageWatchdog observer",
        )
    }

    /// Marks constructor-time registration of `ACTION_TIME_CHANGED` on the owner Handler.
    pub fn mark_time_change_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.time_change_attached,
            "time-change receiver",
        )
    }

    /// Marks the API-34 DeviceConfig listener installed during `PHASE_BOOT_COMPLETED`.
    ///
    /// The listener uses the existing RollbackManagerServiceHandler executor. It must be live
    /// before [`Self::boot_completed`] posts its initial lifetime refresh and staged-session
    /// reconciliation, but never blocks `onStart()` Binder publication.
    pub fn mark_device_config_attached(&self) -> Result<(), String> {
        let mut state = lock_lifecycle(&self.lifecycle)?;
        if state.shutdown {
            return Err("Rollback shutdown has begun".to_owned());
        }
        if !state.published {
            return Err(
                "Rollback DeviceConfig listener attached before Binder publication".to_owned(),
            );
        }
        if state.boot_completed_attempted {
            return Err("Rollback DeviceConfig listener attached after bootCompleted".to_owned());
        }
        if state.device_config_attached {
            return Err("Rollback DeviceConfig listener was marked more than once".to_owned());
        }
        state.device_config_attached = true;
        Ok(())
    }

    /// Posts API-34 boot-completed work only after every real callback source is attached.
    pub fn boot_completed(&self) -> Result<(), String> {
        {
            let mut state = lock_lifecycle(&self.lifecycle)?;
            if state.shutdown {
                return Err("Rollback shutdown has begun".to_owned());
            }
            if state.boot_completed_attempted {
                return Err("Rollback bootCompleted was invoked more than once".to_owned());
            }
            let mut missing = Vec::new();
            if !state.published {
                missing.push("rollback Binder publication");
            }
            if !state.package_installer_attached {
                missing.push("PackageInstaller callbacks");
            }
            if !state.package_attached {
                missing.push("Package lifecycle callbacks");
            }
            if !state.user_attached {
                missing.push("User lifecycle callbacks");
            }
            if !state.watchdog_attached {
                missing.push("PackageWatchdog observer");
            }
            if !state.time_change_attached {
                missing.push("time-change receiver");
            }
            if !state.device_config_attached {
                missing.push("rollback DeviceConfig listener");
            }
            if !missing.is_empty() {
                return Err(format!(
                    "Rollback bootCompleted missing mandatory wiring: {}",
                    missing.join(", ")
                ));
            }
            state.boot_completed_attempted = true;
        }
        self.runtime.boot_completed()
    }

    /// Quits and joins both owner threads. The host calls this off either owner thread.
    pub fn shutdown(&mut self) -> Result<(), String> {
        {
            let mut state = lock_lifecycle(&self.lifecycle)?;
            if state.shutdown {
                return Ok(());
            }
            if self
                .manager_thread
                .as_ref()
                .map_or(false, |thread| thread.queue().is_current_thread())
                || self
                    .health_thread
                    .as_ref()
                    .map_or(false, |thread| thread.queue().is_current_thread())
            {
                return Err("Rollback shutdown cannot join an owner thread from itself".to_owned());
            }
            state.shutdown = true;
        }
        let mut failures = Vec::new();
        if let Some(thread) = self.health_thread.take() {
            if let Err(error) = stop_thread_checked(thread) {
                failures.push(error);
            }
        }
        if let Some(thread) = self.manager_thread.take() {
            if let Err(error) = stop_thread_checked(thread) {
                failures.push(error);
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }
}

impl Drop for NativeRollbackOwner {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn mark_once(
    lifecycle: &Arc<Mutex<Lifecycle>>,
    field: impl FnOnce(&mut Lifecycle) -> &mut bool,
    edge: &str,
) -> Result<(), String> {
    let mut state = lock_lifecycle(lifecycle)?;
    if state.shutdown {
        return Err("Rollback shutdown has begun".to_owned());
    }
    if state.boot_completed_attempted {
        return Err(format!("Rollback {edge} attached after bootCompleted"));
    }
    let value = field(&mut state);
    if *value {
        return Err(format!("Rollback {edge} was marked more than once"));
    }
    *value = true;
    Ok(())
}

fn stop_thread(thread: HandlerThread) {
    let _ = stop_thread_checked(thread);
}

fn stop_thread_checked(thread: HandlerThread) -> Result<(), String> {
    let name = thread.name().to_owned();
    let quit_error = thread
        .quit(false)
        .err()
        .map(|error| format!("quit {name}: {error}"));
    let join_error = match thread.join() {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(format!("join {name}: {error}")),
        Err(_) => Some(format!("join {name}: owner thread panicked")),
    };
    match (quit_error, join_error) {
        (None, None) => Ok(()),
        (Some(error), None) | (None, Some(error)) => Err(error),
        (Some(quit), Some(join)) => Err(format!("{quit}; {join}")),
    }
}

fn check_live(lifecycle: &Arc<Mutex<Lifecycle>>) -> Result<(), String> {
    if lock_lifecycle(lifecycle)?.shutdown {
        Err("Rollback shutdown has begun".to_owned())
    } else {
        Ok(())
    }
}

#[derive(Clone)]
pub struct NativeRollbackPackageInstallerAdapter {
    runtime: Arc<RollbackRuntime>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackPackageInstallerAdapter {
    fn new(runtime: Arc<RollbackRuntime>, lifecycle: Arc<Mutex<Lifecycle>>) -> Self {
        Self { runtime, lifecycle }
    }

    pub fn request_enable(
        &self,
        session_id: i32,
        token: i32,
        completion: Box<dyn FnOnce(i32, i32) + Send>,
    ) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.request_enable(session_id, token, completion)
    }

    pub fn cancel_enable(&self, session_id: i32) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.cancel_enable(session_id)
    }

    pub fn session_finished(&self, session_id: i32, success: bool) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.session_finished(session_id, success)
    }

    pub fn snapshot_and_restore_user_data(
        &self,
        package_name: String,
        user_ids: Vec<i32>,
        app_id: i32,
        ce_data_inode: i64,
        se_info: String,
        token: i32,
    ) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        // API 34 carries this legacy value but RollbackManagerServiceImpl does not consume it.
        let _ = ce_data_inode;
        self.runtime
            .snapshot_and_restore(package_name, user_ids, app_id, se_info, token)
    }

    pub fn notify_staged_session(&self, session_id: i32) -> Result<i32, String> {
        check_live(&self.lifecycle)?;
        self.runtime.notify_staged(session_id)
    }
}

#[derive(Clone)]
pub struct NativeRollbackPackageAdapter {
    runtime: Arc<RollbackRuntime>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackPackageAdapter {
    fn new(runtime: Arc<RollbackRuntime>, lifecycle: Arc<Mutex<Lifecycle>>) -> Self {
        Self { runtime, lifecycle }
    }

    pub fn package_replaced(&self, package_name: String) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.package_replaced(package_name)
    }

    pub fn package_fully_removed(&self, package_name: String) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.package_removed(package_name)
    }
}

#[derive(Clone)]
pub struct NativeRollbackUserAdapter {
    runtime: Arc<RollbackRuntime>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackUserAdapter {
    fn new(runtime: Arc<RollbackRuntime>, lifecycle: Arc<Mutex<Lifecycle>>) -> Self {
        Self { runtime, lifecycle }
    }

    /// Synchronous barrier: no package for this user may start before this returns.
    pub fn user_unlocking(&self, user_id: i32) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.user_unlocking(user_id)
    }
}

#[derive(Clone)]
pub struct NativeRollbackTimeConfigAdapter {
    runtime: Arc<RollbackRuntime>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackTimeConfigAdapter {
    fn new(runtime: Arc<RollbackRuntime>, lifecycle: Arc<Mutex<Lifecycle>>) -> Self {
        Self { runtime, lifecycle }
    }

    pub fn time_changed(&self) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.time_changed()
    }

    pub fn rollback_lifetime_changed(&self) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime.rollback_lifetime_changed()
    }
}

#[derive(Clone)]
pub struct NativeRollbackHealthAdapter {
    runtime: Arc<RollbackRuntime>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeRollbackHealthAdapter {
    fn new(runtime: Arc<RollbackRuntime>, lifecycle: Arc<Mutex<Lifecycle>>) -> Self {
        Self { runtime, lifecycle }
    }

    pub fn name(&self) -> &'static str {
        "rollback-observer"
    }

    pub fn is_persistent(&self) -> bool {
        true
    }

    pub fn health_check_impact(
        &self,
        failed_package: Option<VersionedPackage>,
        failure_reason: i32,
    ) -> Result<i32, String> {
        check_live(&self.lifecycle)?;
        Ok(self
            .runtime
            .health_impact(failed_package.as_ref(), failure_reason))
    }

    pub fn execute(
        &self,
        failed_package: Option<VersionedPackage>,
        failure_reason: i32,
    ) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime
            .execute_health_mitigation(failed_package, failure_reason)
    }

    pub fn may_observe_package(&self, package_name: &str) -> Result<bool, String> {
        check_live(&self.lifecycle)?;
        Ok(self.runtime.may_observe_package(package_name))
    }

    pub fn log_apex_revert(
        &self,
        failed_package_names: Vec<String>,
        failing_native_process: String,
    ) -> Result<(), String> {
        check_live(&self.lifecycle)?;
        self.runtime
            .log_apex_revert(failed_package_names, failing_native_process)
    }
}
