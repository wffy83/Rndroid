// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/PackageWatchdog.java
// Copyright (C) 2018 The Android Open Source Project

//! Native Android 14 PackageWatchdog authority.
//!
//! The authority retains only PackageWatchdog's policy. Package, Rollback, RescueParty,
//! Connectivity, SettingsProvider and service binding remain live owner-specific dependencies.
//! Both supplied Handlers are existing system-server loopers; this crate creates no thread.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_package_watchdog;
#[cfg(not(native_services_image))]
extern crate native_connectivity_module_connector_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod contracts;
mod model;
mod persistence;
mod context_service;

pub use contracts::*;
pub use model::{FailureReason, HealthCheckState, ObserverImpact, VersionedPackage};
pub use context_service::{ContextHealthCheckConnector, ConnectivityHealthAuthority};

use model::{
    MonitoredPackage, ObserverRecord, DEFAULT_BOOT_LOOP_TRIGGER_COUNT,
    DEFAULT_BOOT_LOOP_TRIGGER_WINDOW_MILLIS, DEFAULT_DEESCALATION_WINDOW_MILLIS,
    DEFAULT_OBSERVING_DURATION_MILLIS, DEFAULT_TRIGGER_FAILURE_COUNT,
    DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS,
};
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigChangeListener,
    NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerExecutor, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_monitor_client::Monitor;
use native_framework::native_context_impl::NativeApplicationContext;
use persistence::WatchdogStore;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(target_os = "android"))]
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const DEVICE_CONFIG_NAMESPACE_ROLLBACK: &str = "rollback";
pub const PROPERTY_WATCHDOG_TRIGGER_DURATION_MILLIS: &str =
    "watchdog_trigger_failure_duration_millis";
pub const PROPERTY_WATCHDOG_TRIGGER_FAILURE_COUNT: &str = "watchdog_trigger_failure_count";
pub const PROPERTY_WATCHDOG_EXPLICIT_HEALTH_CHECK_ENABLED: &str =
    "watchdog_explicit_health_check_enabled";

const PROP_RESCUE_BOOT_COUNT: &str = "sys.rescue_boot_count";
const PROP_RESCUE_BOOT_START: &str = "sys.rescue_boot_start";
const PROP_BOOT_MITIGATION_START: &str = "sys.boot_mitigation_start";
const PROP_BOOT_MITIGATION_COUNT: &str = "sys.boot_mitigation_count";
const PROP_UPDATABLE_CRASHING: &str = "sys.init.updatable_crashing";

pub type PackageWatchdogError = Box<dyn std::error::Error + Send + Sync>;

const NATIVE_CRASH_POLLING_INTERVAL_MILLIS: u64 = 30_000;
const NUMBER_OF_NATIVE_CRASH_POLLS: i32 = 10;
const WHAT_SYNC_STATE: i32 = 1;
const WHAT_SYNC_REQUESTS: i32 = 2;
const WHAT_NATIVE_CRASH_POLL: i32 = 3;
const WHAT_SAVE: i32 = 1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct NativePackageWatchdogDependencies {
    pub data_root: PathBuf,
    pub metadata_root: PathBuf,
    /// Handler on the thread constructing AMS (`Looper.myLooper()`), not AMS's worker/UI loop.
    pub short_handler: Handler,
    /// The existing system-server BackgroundThread Handler.
    pub long_handler: Handler,
    pub clock: Arc<dyn WatchdogClock>,
    pub system_properties: Arc<dyn WatchdogSystemProperties>,
    /// Only later failure/mitigation callbacks use these queries. They are not a constructor
    /// or onPackagesReady dependency; missing attachment remains an explicit reached-path error.
    pub packages: Option<Arc<dyn PackageWatchdogPackageAuthority>>,
    pub context: NativeApplicationContext,
    /// Same process-shared Settings client, with AMS's original UI Context selected.
    pub device_config: SystemServerDeviceConfig,
    /// That Context's main executor Handler; independent of the constructor's short Handler.
    pub main_handler: Handler,
    pub explicit_health_connector: Arc<dyn ExplicitHealthCheckServiceConnector>,
    pub connectivity: Arc<dyn ConnectivityModuleHealthAuthority>,
}

struct LiveObserver {
    record: ObserverRecord,
    endpoint: Option<Arc<dyn PackageHealthObserver>>,
}

struct ExplicitState {
    enabled: bool,
    next_binding_generation: u64,
    binding_generation: Option<u64>,
    remote: Option<Arc<dyn ExplicitHealthCheckRemote>>,
}

impl Default for ExplicitState {
    fn default() -> Self {
        Self {
            enabled: true,
            next_binding_generation: 1,
            binding_generation: None,
            remote: None,
        }
    }
}

struct State {
    observers: Vec<LiveObserver>,
    packages_ready: bool,
    boot_completed: bool,
    settings_registrations: Vec<NativeDeviceConfigListenerRegistration>,
    _connectivity_registration: Option<Arc<dyn ConnectivityHealthRegistration>>,
    requested_health_check_packages: Arc<Mutex<BTreeSet<Option<String>>>>,
    sync_required: bool,
    explicit: ExplicitState,
    trigger_failure_duration_millis: i64,
    trigger_failure_count: usize,
    uptime_at_last_state_sync: i64,
    native_crash_polls_remaining: i32,
    diagnostics: Vec<String>,
}

enum ShortEvent {
    SyncState,
    SyncRequests,
    NativeCrashPoll,
    NetworkStackFailure(String),
}

enum LongEvent {
    StartObserving {
        observer: Arc<dyn PackageHealthObserver>,
        package_names: Vec<String>,
        duration_millis: i64,
    },
    Unregister(String),
    PackageFailure(Vec<VersionedPackage>, FailureReason),
    ExplicitFailures {
        observer: Arc<dyn PackageHealthObserver>,
        package_names: Vec<String>,
    },
    PackageRemoved(String),
    Save,
}

struct Inner {
    store: WatchdogStore,
    mitigation_metadata: PathBuf,
    short: TypedHandler<ShortEvent>,
    long: TypedHandler<LongEvent>,
    clock: Arc<dyn WatchdogClock>,
    system_properties: Arc<dyn WatchdogSystemProperties>,
    packages: Option<Arc<dyn PackageWatchdogPackageAuthority>>,
    context: NativeApplicationContext,
    device_config: SystemServerDeviceConfig,
    main_handler: Handler,
    policy_lock: Monitor,
    controller_lock: Monitor,
    explicit_health_connector: Arc<dyn ExplicitHealthCheckServiceConnector>,
    connectivity: Arc<dyn ConnectivityModuleHealthAuthority>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct NativePackageWatchdog {
    inner: Arc<Inner>,
}

impl NativePackageWatchdog {
    pub fn new(dependencies: NativePackageWatchdogDependencies) -> Result<Arc<Self>, PackageWatchdogError> {
        // AOSP construction only creates its dependencies and restores policy. Package
        // resolution and service binding are reached later by syncRequests, not preflighted.
        let store = WatchdogStore::for_data_root(&dependencies.data_root);
        let mut persisted = Vec::new();
        let mut diagnostics = Vec::new();
        store.load(&mut persisted, &mut diagnostics)?;
        let observers = persisted
            .into_iter()
            .map(|record| LiveObserver {
                record,
                endpoint: None,
            })
            .collect();

        let inner = Arc::new_cyclic(|weak: &Weak<Inner>| {
            let short_weak = weak.clone();
            let short_dispatcher: Arc<dyn TypedEventDispatcher<ShortEvent>> =
                Arc::new(ShortDispatcher(short_weak));
            let long_weak = weak.clone();
            let long_dispatcher: Arc<dyn TypedEventDispatcher<LongEvent>> =
                Arc::new(LongDispatcher(long_weak));
            Inner {
                store,
                mitigation_metadata: dependencies
                    .metadata_root
                    .join("watchdog/mitigation_count.txt"),
                short: dependencies
                    .short_handler
                    .create_handler(false, false)
                    .typed(short_dispatcher),
                long: dependencies
                    .long_handler
                    .create_handler(false, false)
                    .typed(long_dispatcher),
                clock: dependencies.clock,
                system_properties: dependencies.system_properties,
                packages: dependencies.packages,
                context: dependencies.context,
                device_config: dependencies.device_config,
                main_handler: dependencies.main_handler,
                policy_lock: Monitor::new(),
                controller_lock: Monitor::new(),
                explicit_health_connector: dependencies.explicit_health_connector,
                connectivity: dependencies.connectivity,
                state: Mutex::new(State {
                    observers,
                    packages_ready: false,
                    boot_completed: false,
                    settings_registrations: Vec::new(),
                    _connectivity_registration: None,
                    requested_health_check_packages: Arc::new(Mutex::new(BTreeSet::new())),
                    sync_required: false,
                    explicit: ExplicitState::default(),
                    trigger_failure_duration_millis: DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS,
                    trigger_failure_count: DEFAULT_TRIGGER_FAILURE_COUNT,
                    uptime_at_last_state_sync: 0,
                    native_crash_polls_remaining: NUMBER_OF_NATIVE_CRASH_POLLS,
                    diagnostics,
                }),
            }
        });
        Ok(Arc::new(Self { inner }))
    }

    /// Called from AMS at `PHASE_THIRD_PARTY_APPS_CAN_START`.
    pub fn on_packages_ready(&self) -> Result<(), PackageWatchdogError> {
        let _policy = self.inner.policy_lock.enter();
        lock_unpoisoned(&self.inner.state).packages_ready = true;
        // Controller consumers are intrinsic methods of this instance; they exist before
        // listener registration/config reads, just as setCallbacks precedes those calls.
        // The shared DeviceConfig table owns this original strong listener reference.
        let inner = self.inner.clone();
        let listener: Arc<dyn NativeDeviceConfigChangeListener> = Arc::new(move |_| {
            // onPropertyChanged catches Exception, but the initial updateConfigs does not.
            if let Err(error) = inner.update_configs() {
                inner.record_diagnostic(format!("Failed to reload device config changes: {error}"));
            }
        });
        let settings_registration = self.inner.device_config.register_namespace_listener(
            DEVICE_CONFIG_NAMESPACE_ROLLBACK,
            Arc::new(HandlerExecutor::new(&self.inner.main_handler)),
            listener,
        )?;
        lock_unpoisoned(&self.inner.state).settings_registrations.push(settings_registration);
        self.inner.update_configs()?;

        let inner = self.inner.clone();
        let connectivity_registration = self.inner.connectivity.register_health_listener(
            Arc::new(move |package_name: String| {
                // Connectivity's listener invokes Package query on its calling thread, then
                // queues only onPackageFailure's original long-handler work.
                inner.handle_short(ShortEvent::NetworkStackFailure(package_name))
            }),
        )?;
        lock_unpoisoned(&self.inner.state)._connectivity_registration = Some(connectivity_registration);
        Ok(())
    }

    /// AMS boot-completed publication only opens the post-install polling gate. Rollback's real
    /// boot-completed callback decides whether available rollbacks justify scheduling polls.
    pub fn on_boot_completed(&self) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.inner.state);
        if !state.packages_ready {
            return Err("PackageWatchdog boot completion preceded packages-ready".to_owned());
        }
        state.boot_completed = true;
        Ok(())
    }

    pub fn register_health_observer(
        &self,
        observer: Arc<dyn PackageHealthObserver>,
    ) -> Result<(), String> {
        let _policy = self.inner.policy_lock.enter();
        let name = observer.name().to_owned();
        if name.is_empty() {
            return Err("PackageHealthObserver name is empty".to_owned());
        }
        let added = {
            let mut state = lock_unpoisoned(&self.inner.state);
            if let Some(existing) = state
                .observers
                .iter_mut()
                .find(|existing| existing.record.name.as_deref() == Some(name.as_str()))
            {
                existing.endpoint = Some(observer);
                false
            } else {
                state.observers.push(LiveObserver {
                    record: ObserverRecord {
                        name: Some(name),
                        packages: Vec::new(),
                    },
                    endpoint: Some(observer),
                });
                true
            }
        };
        if added {
            self.inner.sync_state();
        }
        Ok(())
    }

    pub fn start_observing_health(
        &self,
        observer: Arc<dyn PackageHealthObserver>,
        package_names: Vec<String>,
        duration_millis: i64,
    ) -> Result<(), String> {
        if package_names.is_empty() {
            return Ok(());
        }
        let duration_millis = if duration_millis < 1 {
            DEFAULT_OBSERVING_DURATION_MILLIS
        } else {
            duration_millis
        };
        self.inner.send_long(
            LongEvent::StartObserving {
                observer,
                package_names,
                duration_millis,
            },
            0,
        )
    }

    pub fn unregister_health_observer(
        &self,
        observer_name: impl Into<String>,
    ) -> Result<(), String> {
        self.inner
            .send_long(LongEvent::Unregister(observer_name.into()), 0)
    }

    pub fn on_package_failure(
        &self,
        packages: Vec<VersionedPackage>,
        reason: FailureReason,
    ) -> Result<(), String> {
        self.inner
            .send_long(LongEvent::PackageFailure(packages, reason), 0)
    }

    /// Original mLongTaskHandler.post with the SAME capturing Runnable/source.
    /// Ignore a false enqueue result, but retain an original construction/print failure.
    pub fn on_package_failure_original(&self, packages: Vec<VersionedPackage>, reason: FailureReason)
        -> Result<(),CallbackFailure> {
        let callback = Arc::new(PackageFailureRunnable { owner: self.inner.clone(), packages, reason,
            identity: native_framework::native_handler_runtime::CallbackToken::new() });
        let message = native_framework::native_message::obtain_with_callback(Some(callback));
        unsafe { self.inner.long.handler().send_message(message.as_raw()) }.map(|_| ())
    }

    /// Package's removal broadcast/lifecycle edge; this only removes Watchdog-owned monitoring.
    pub fn on_package_removed(&self, package_name: impl Into<String>) -> Result<(), String> {
        self.inner
            .send_long(LongEvent::PackageRemoved(package_name.into()), 0)
    }

    pub fn note_boot(&self) -> Result<(), CallbackFailure> {
        self.inner.note_boot().map_err(|error| match error.downcast::<CallbackFailure>() {
            Ok(original) => *original,
            Err(original) => CallbackFailure::from_boxed(original),
        })
    }

    /// Original void scheduling method. Its SystemServer caller owns the boot-completed
    /// ordering; posting does not assert readiness or expose Handler's boolean return.
    pub fn schedule_native_crash_mitigation(&self) {
        let remaining = lock_unpoisoned(&self.inner.state).native_crash_polls_remaining;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PackageWatchdog", &format!(
            "Scheduling {remaining} polls to check and mitigate native crashes"));
        self.inner
            .send_short(ShortEvent::NativeCrashPoll, WHAT_NATIVE_CRASH_POLL, 0);
    }

    /// PackageManagerService.shutdown's synchronous `writeNow` edge.
    pub fn write_now(&self) -> Result<(), String> {
        self.inner.write_now()
    }

    pub fn take_diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.state).diagnostics)
    }

    /// Snapshot used by RollbackManagerService dump without exposing mutable watchdog state.
    pub fn dump_lines(&self) -> Vec<String> {
        let state = lock_unpoisoned(&self.inner.state);
        let mut lines = vec!["Package Watchdog status".to_owned()];
        for observer in &state.observers {
            lines.push(format!("  Observer name: {}", observer.record.name.as_deref().unwrap_or("null")));
            lines.push(format!(
                "    Persistent: {}",
                observer
                    .endpoint
                    .as_ref()
                    .map_or(false, |endpoint| endpoint.is_persistent())
            ));
            for package in &observer.record.packages {
                lines.push(format!("    {}:", package.name.as_deref().unwrap_or("null")));
                lines.push(format!(
                    "      # Failures: {}",
                    package.failure_history.len()
                ));
                lines.push(format!(
                    "      Monitoring duration remaining: {}ms",
                    package.duration_millis
                ));
                lines.push(format!(
                    "      Explicit health check duration: {}ms",
                    package.health_check_duration_millis
                ));
                lines.push(format!(
                    "      Health check state: {}",
                    match package.health_check_state {
                        HealthCheckState::Active => "ACTIVE",
                        HealthCheckState::Inactive => "INACTIVE",
                        HealthCheckState::Passed => "PASSED",
                        HealthCheckState::Failed => "FAILED",
                    }
                ));
            }
        }
        lines
    }
}

/// Original compiler-generated capturing lambda, represented by its actual
/// Native private declaration rather than an invented Java synthetic class.
struct PackageFailureRunnable {
    owner: Arc<Inner>,
    packages: Vec<VersionedPackage>,
    reason: FailureReason,
    identity: native_framework::native_handler_runtime::CallbackToken,
}
impl native_framework::native_message::RustMessageCallback for PackageFailureRunnable {
    fn identity(&self) -> native_framework::native_handler_runtime::CallbackToken { self.identity }
    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some(std::any::type_name::<Self>().to_utf16_vec())
    }
    unsafe fn run(&self) -> Result<(),CallbackFailure> {
        self.owner.handle_long(LongEvent::PackageFailure(self.packages.clone(), self.reason))
    }
}

impl Inner {
    fn versioned_package(&self, name: &str) -> Result<Option<VersionedPackage>, String> {
        self.packages.as_ref().ok_or_else(||
            "PackageWatchdog later package-failure query authority is not attached".to_owned())?
            .versioned_package_any_user_then_apex(name)
    }
    fn handle_short(self: &Arc<Self>, event: ShortEvent) -> Result<(), CallbackFailure> {
        match event {
            ShortEvent::SyncState => self.sync_state(),
            ShortEvent::SyncRequests => self.sync_requests().map_err(callback_failure)?,
            ShortEvent::NativeCrashPoll => self.native_crash_poll(),
            ShortEvent::NetworkStackFailure(package_name) => {
                match self.versioned_package(&package_name)
                {
                    Ok(Some(package)) => {
                        let _ = self.send_long(
                            LongEvent::PackageFailure(
                                vec![package],
                                FailureReason::ExplicitHealthCheck,
                            ),
                            0,
                        );
                    }
                    Ok(None) => self.record_diagnostic(format!(
                        "network stack failure package {package_name:?} was not installed"
                    )),
                    Err(error) => self.record_diagnostic(format!(
                        "resolve network stack failure package {package_name:?}: {error}"
                    )),
                }
            }
        }
        Ok(())
    }

    fn handle_long(self: &Arc<Self>, event: LongEvent) -> Result<(), CallbackFailure> {
        match event {
            LongEvent::StartObserving {
                observer,
                package_names,
                duration_millis,
            } => self.start_observing(observer, package_names, duration_millis),
            LongEvent::Unregister(name) => {
                lock_unpoisoned(&self.state)
                    .observers
                    .retain(|observer| observer.record.name.as_deref() != Some(name.as_str()));
                self.sync_state();
            }
            LongEvent::PackageFailure(packages, reason) => {
                if reason.is_immediate() {
                    self.handle_failure_immediately(packages.first(), reason);
                } else {
                    for package in packages {
                        self.handle_thresholded_failure(&package, reason);
                    }
                }
            }
            LongEvent::ExplicitFailures {
                observer,
                package_names,
            } => {
                for package_name in package_names {
                    match self.versioned_package(&package_name)
                    {
                        Ok(Some(package)) => {
                            if let Err(error) = observer.execute(
                                Some(&package),
                                FailureReason::ExplicitHealthCheck,
                                1,
                            ) {
                                self.record_diagnostic(format!(
                                    "execute explicit health failure for {package_name}: {error}"
                                ));
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.record_diagnostic(format!(
                            "resolve explicit health failure package {package_name}: {error}"
                        )),
                    }
                }
            }
            LongEvent::PackageRemoved(package_name) => {
                let changed = {
                    let mut state = lock_unpoisoned(&self.state);
                    let mut changed = false;
                    for observer in &mut state.observers {
                        let before = observer.record.packages.len();
                        observer
                            .record
                            .packages
                            .retain(|package| package.name.as_deref() != Some(package_name.as_str()));
                        changed |= before != observer.record.packages.len();
                    }
                    state.observers.retain(|observer| {
                        !observer.record.packages.is_empty()
                            || observer
                                .endpoint
                                .as_ref()
                                .map_or(false, |endpoint| endpoint.is_persistent())
                    });
                    changed
                };
                if changed {
                    self.sync_state();
                }
            }
            LongEvent::Save => {
                self.save_snapshot().map_err(CallbackFailure::from_boxed)?;
            }
        }
        Ok(())
    }

    fn start_observing(
        self: &Arc<Self>,
        observer: Arc<dyn PackageHealthObserver>,
        package_names: Vec<String>,
        duration_millis: i64,
    ) {
        self.sync_state();
        let mut packages = Vec::new();
        for name in package_names {
            if !packages
                .iter()
                .any(|package: &MonitoredPackage| package.name.as_deref() == Some(name.as_str()))
            {
                packages.push(MonitoredPackage::new(name, duration_millis));
            }
        }
        if packages.is_empty() {
            return;
        }
        let name = observer.name().to_owned();
        {
            let mut state = lock_unpoisoned(&self.state);
            if let Some(existing) = state
                .observers
                .iter_mut()
                .find(|existing| existing.record.name.as_deref() == Some(name.as_str()))
            {
                existing.record.update_packages(packages);
                existing.endpoint = Some(observer);
            } else {
                state.observers.push(LiveObserver {
                    record: ObserverRecord { name: Some(name), packages },
                    endpoint: Some(observer),
                });
            }
        }
        self.sync_state();
    }

    fn handle_failure_immediately(
        &self,
        package: Option<&VersionedPackage>,
        reason: FailureReason,
    ) {
        let observers = self.registered_observers();
        let mut selected: Option<(ObserverImpact, Arc<dyn PackageHealthObserver>)> = None;
        for observer in observers {
            match observer.on_health_check_failed(package, reason, 1) {
                Ok(ObserverImpact::None) => {}
                Ok(impact) if selected.as_ref().map_or(true, |current| impact < current.0) => {
                    selected = Some((impact, observer));
                }
                Ok(_) => {}
                Err(error) => self.record_diagnostic(format!(
                    "observer {:?} impact query failed: {error}",
                    observer.name()
                )),
            }
        }
        if let Some((_, observer)) = selected {
            if let Err(error) = observer.execute(package, reason, 1) {
                self.record_diagnostic(format!(
                    "observer {:?} mitigation failed: {error}",
                    observer.name()
                ));
            }
        }
    }

    fn handle_thresholded_failure(&self, package: &VersionedPackage, reason: FailureReason) {
        let observers = self.registered_observers();
        let mut selected: Option<(
            ObserverImpact,
            Arc<dyn PackageHealthObserver>,
            Option<String>,
        )> = None;
        for observer in observers {
            let name = observer.name().to_owned();
            let exists = {
                let state = lock_unpoisoned(&self.state);
                state
                    .observers
                    .iter()
                    .find(|entry| entry.record.name.as_deref() == Some(name.as_str()))
                    .and_then(|entry| entry.record.package(&package.package_name))
                    .is_some()
            };
            let may_observe = if exists {
                true
            } else if observer.is_persistent() {
                match observer.may_observe_package(&package.package_name) {
                    Ok(value) => value,
                    Err(error) => {
                        self.record_diagnostic(format!(
                            "observer {name:?} package eligibility failed: {error}"
                        ));
                        false
                    }
                }
            } else {
                false
            };
            if !may_observe {
                continue;
            }
            let (triggered, mitigation_count, monitored_name) = {
                let mut state = lock_unpoisoned(&self.state);
                let now = self.clock.uptime_millis();
                let failure_duration = state.trigger_failure_duration_millis;
                let failure_count = state.trigger_failure_count;
                let Some(entry) = state
                    .observers
                    .iter_mut()
                    .find(|entry| entry.record.name.as_deref() == Some(name.as_str()))
                else {
                    continue;
                };
                if entry.record.package(&package.package_name).is_none() {
                    entry.record.packages.push(MonitoredPackage::new(
                        package.package_name.clone(),
                        DEFAULT_OBSERVING_DURATION_MILLIS,
                    ));
                }
                let Some(monitored) = entry.record.package_mut(&package.package_name) else {
                    continue;
                };
                let triggered = monitored.on_failure(now, failure_duration, failure_count);
                let mitigation_count = monitored.mitigation_count(now).saturating_add(1) as i32;
                (triggered, mitigation_count, Some(name.clone()))
            };
            if !triggered {
                continue;
            }
            match observer.on_health_check_failed(Some(package), reason, mitigation_count) {
                Ok(ObserverImpact::None) => {}
                Ok(impact) if selected.as_ref().map_or(true, |current| impact < current.0) => {
                    selected = Some((impact, observer, monitored_name));
                }
                Ok(_) => {}
                Err(error) => self
                    .record_diagnostic(format!("observer {name:?} impact query failed: {error}")),
            }
        }
        let Some((_, observer, monitored_name)) = selected else {
            return;
        };
        let mitigation_count = if let Some(observer_name) = monitored_name {
            let mut state = lock_unpoisoned(&self.state);
            let now = self.clock.uptime_millis();
            state
                .observers
                .iter_mut()
                .find(|entry| entry.record.name.as_deref() == Some(observer_name.as_str()))
                .and_then(|entry| entry.record.package_mut(&package.package_name))
                .map(|monitored| {
                    monitored.note_mitigation_call(now);
                    monitored.mitigation_count(now) as i32
                })
                .unwrap_or(1)
        } else {
            1
        };
        if let Err(error) = observer.execute(Some(package), reason, mitigation_count) {
            self.record_diagnostic(format!(
                "observer {:?} mitigation failed: {error}",
                observer.name()
            ));
        }
    }

    fn registered_observers(&self) -> Vec<Arc<dyn PackageHealthObserver>> {
        lock_unpoisoned(&self.state)
            .observers
            .iter()
            .filter_map(|observer| observer.endpoint.clone())
            .collect()
    }

    fn sync_state(self: &Arc<Self>) {
        let _policy = self.policy_lock.enter();
        let now = self.clock.uptime_millis();
        let (failures, next_sync) = {
            let mut state = lock_unpoisoned(&self.state);
            let elapsed = if state.uptime_at_last_state_sync == 0 {
                0
            } else {
                now.saturating_sub(state.uptime_at_last_state_sync)
            };
            let mut failures = Vec::new();
            if elapsed > 0 {
                for observer in &mut state.observers {
                    let mut failed_names = Vec::new();
                    for package in &mut observer.record.packages {
                        let old_state = package.health_check_state;
                        let new_state = package.handle_elapsed_time(elapsed);
                        if old_state != HealthCheckState::Failed
                            && new_state == HealthCheckState::Failed
                        {
                            // getVersionedPackage(null) returns null without querying Package.
                            if let Some(name) = package.name.clone() { failed_names.push(name); }
                        }
                    }
                    observer
                        .record
                        .packages
                        .retain(|package| !package.expired());
                    if !failed_names.is_empty() {
                        if let Some(endpoint) = observer.endpoint.clone() {
                            failures.push((endpoint, failed_names));
                        }
                    }
                }
                state.observers.retain(|observer| {
                    !observer.record.packages.is_empty()
                        || observer
                            .endpoint
                            .as_ref()
                            .map_or(false, |endpoint| endpoint.is_persistent())
                });
            }
            let next_sync = state
                .observers
                .iter()
                .flat_map(|observer| observer.record.packages.iter())
                .map(MonitoredPackage::shortest_schedule_duration)
                .min()
                .unwrap_or(i64::MAX);
            state.uptime_at_last_state_sync = if next_sync == i64::MAX { 0 } else { now };
            (failures, next_sync)
        };

        for (observer, package_names) in failures {
            let _ = self.send_long(
                LongEvent::ExplicitFailures {
                    observer,
                    package_names,
                },
                0,
            );
        }
        self.schedule_save();
        self.schedule_sync_requests();
        self.short.handler().remove_messages(WHAT_SYNC_STATE);
        if next_sync != i64::MAX {
            self.send_short(
                ShortEvent::SyncState,
                WHAT_SYNC_STATE,
                u64::try_from(next_sync).unwrap_or(u64::MAX),
            );
        }
    }

    fn schedule_save(&self) {
        if !self.long.handler().has_messages(WHAT_SAVE, None) {
            let _ = self.send_long(LongEvent::Save, WHAT_SAVE);
        }
    }

    fn schedule_sync_requests(&self) {
        self.short.handler().remove_messages(WHAT_SYNC_REQUESTS);
        self.send_short(ShortEvent::SyncRequests, WHAT_SYNC_REQUESTS, 0);
    }

    fn sync_requests(self: &Arc<Self>) -> Result<(), PackageWatchdogError> {
        let desired = {
            let _policy = self.policy_lock.enter();
            let mut state = lock_unpoisoned(&self.state);
            if !state.packages_ready {
                return Ok(());
            }
            let desired: BTreeSet<Option<String>> = state
                .observers
                .iter()
                .flat_map(|observer| observer.record.packages.iter())
                .filter(|package| package.pending_health_check())
                .map(|package| package.name.clone())
                .collect();
            if !state.sync_required
                && desired == *lock_unpoisoned(&state.requested_health_check_packages)
                && !desired.is_empty()
            {
                return Ok(());
            }
            let desired = Arc::new(Mutex::new(desired));
            state.requested_health_check_packages = desired.clone();
            desired
        };
        self.drive_explicit_sync(desired)?;
        // The original clears this only after calling the controller, outside mLock.
        lock_unpoisoned(&self.state).sync_required = false;
        Ok(())
    }

    fn drive_explicit_sync(self: &Arc<Self>, desired: Arc<Mutex<BTreeSet<Option<String>>>>) -> Result<(), PackageWatchdogError> {
        let controller = self.controller_lock.enter();
        let (enabled, binding_generation, remote) = {
            let state = lock_unpoisoned(&self.state);
            (
                state.explicit.enabled,
                state.explicit.binding_generation,
                state.explicit.remote.clone(),
            )
        };
        if !enabled {
            drop(controller);
            self.apply_supported_packages(&[]);
            // Controller.syncRequests(disabled) notifies supported(empty); it does not
            // eagerly unbind an outstanding connection.
            return Ok(());
        }
        let Some(remote) = remote else {
            self.bind_explicit()?;
            return Ok(());
        };
        let Some(binding_generation) = binding_generation else {
            self.record_diagnostic("explicit remote exists without binding generation".to_owned());
            return Ok(());
        };
        let weak = Arc::downgrade(self);
        let callback = Arc::new(move |packages: Vec<SupportedPackage>| {
            if let Some(inner) = weak.upgrade() {
                return inner.on_supported_packages(binding_generation,
                    desired.clone(), packages).map_err(callback_failure);
            }
            Ok(())
        });
        if let Err(error) = remote.get_supported_packages(callback) {
            if !error.is_remote_transport_failure() { return Err(error.into()); }
            self.record_diagnostic(format!("get supported explicit-health packages: {error}"));
        }
        Ok(())
    }

    fn bind_explicit(self: &Arc<Self>) -> Result<(), PackageWatchdogError> {
        let _controller = self.controller_lock.enter();
        {
            let state = lock_unpoisoned(&self.state);
            if !state.explicit.enabled || state.explicit.binding_generation.is_some() {
                return Ok(());
            }
        }
        let Some(service) = context_service::resolve(&self.context)? else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "ExplicitHealthCheckController",
                "Explicit health check service not found", None);
            self.record_diagnostic("explicit health check service not found".to_owned());
            return Ok(());
        };
        if service.required_permission.as_deref() != Some(BIND_EXPLICIT_HEALTH_CHECK_SERVICE_PERMISSION) {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ExplicitHealthCheckController",
                "Explicit health check service does not require BIND_EXPLICIT_HEALTH_CHECK_SERVICE");
            self.record_diagnostic(format!(
                "explicit health service {}/{} does not require {}",
                service.package_name, service.class_name, BIND_EXPLICIT_HEALTH_CHECK_SERVICE_PERMISSION));
            return Ok(());
        }
        let generation = {
            let mut state = lock_unpoisoned(&self.state);
            let generation = state.explicit.next_binding_generation;
            state.explicit.next_binding_generation = generation.wrapping_add(1);
            state.explicit.binding_generation = Some(generation);
            generation
        };
        let callbacks: Arc<dyn ExplicitHealthCheckConnectionCallbacks> =
            Arc::new(ExplicitConnectionCallbacks {
                owner: Arc::downgrade(self),
                generation,
            });
        // The original ignores bind=false and leaves mConnection assigned, including when
        // bind throws. The same Context dispatcher therefore remains available for unbind.
        let _ = self.explicit_health_connector.bind_as_user(
            &service,
            SYSTEM_USER_ID,
            generation,
            callbacks,
        )?;
        Ok(())
    }

    fn explicit_connected(
        self: &Arc<Self>,
        generation: u64,
        remote: Arc<dyn ExplicitHealthCheckRemote>,
    ) -> Result<(), PackageWatchdogError> {
        let controller = self.controller_lock.enter();
        {
            let mut state = lock_unpoisoned(&self.state);
            let _ = generation;
            if !state.explicit.enabled {
                drop(state);
                self.unbind_explicit(generation)?;
                return Ok(());
            }
            state.explicit.remote = Some(remote.clone());
        }
        let weak = Arc::downgrade(self);
        let callback = Arc::new(move |package_name: Option<String>| {
            let Some(package_name) = package_name.filter(|package| !package.is_empty()) else {
                native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "ExplicitHealthCheckController",
                    "Empty package passed explicit health check?", None);
                return Ok(());
            };
            if let Some(inner) = weak.upgrade() {
                inner.health_check_passed(&package_name);
            }
            Ok(())
        });
        if let Err(error) = remote.set_passed_callback(callback) {
            if !error.is_remote_transport_failure() { return Err(error.into()); }
            self.record_diagnostic(format!("set explicit health passed callback: {error}"));
        }
        drop(controller);
        {
            let mut state = lock_unpoisoned(&self.state);
            state.sync_required = true;
        }
        self.schedule_sync_requests();
        Ok(())
    }

    fn explicit_binding_died(self: &Arc<Self>, generation: u64) -> Result<(), PackageWatchdogError> {
        self.unbind_explicit(generation)?;
        self.bind_explicit()
    }

    fn unbind_explicit(&self, _generation: u64) -> Result<(), PackageWatchdogError> {
        let _controller = self.controller_lock.enter();
        let generation = {
            let state = lock_unpoisoned(&self.state);
            if state.explicit.remote.is_none() { return Ok(()); }
            state.explicit.binding_generation.expect("same controller connection for live remote")
        };
        // Context.forgetServiceDispatcher/unregister precedes clearing controller fields.
        self.explicit_health_connector.unbind(generation)?;
        {
            let mut state = lock_unpoisoned(&self.state);
            state.explicit.remote = None;
            state.explicit.binding_generation = None;
        }
        Ok(())
    }

    fn on_supported_packages(
        self: &Arc<Self>,
        binding_generation: u64,
        desired: Arc<Mutex<BTreeSet<Option<String>>>>,
        packages: Vec<SupportedPackage>,
    ) -> Result<(), PackageWatchdogError> {
        self.apply_supported_packages(&packages);
        let _controller = self.controller_lock.enter();
        let remote = {
            let state = lock_unpoisoned(&self.state);
            if !state.explicit.enabled { return Ok(()); }
            state.explicit.remote.clone()
        };
        let Some(remote) = remote else { self.bind_explicit()?; return Ok(()); };
        let weak = Arc::downgrade(self);
        let callback = Arc::new(move |previous: Option<Vec<Option<String>>>| {
            if let Some(inner) = weak.upgrade() {
                return inner.on_requested_packages(binding_generation,
                    desired.clone(), &packages, previous).map_err(callback_failure);
            }
            Ok(())
        });
        if let Err(error) = remote.get_requested_packages(callback) {
            if !error.is_remote_transport_failure() { return Err(error.into()); }
            self.record_diagnostic(format!("get requested explicit-health packages: {error}"));
        }
        Ok(())
    }

    fn on_requested_packages(
        self: &Arc<Self>,
        binding_generation: u64,
        desired: Arc<Mutex<BTreeSet<Option<String>>>>,
        supported_packages: &[SupportedPackage],
        packages: Option<Vec<Option<String>>>,
    ) -> Result<(), PackageWatchdogError> {
        let _controller = self.controller_lock.enter();
        // This is the same Set stored in PackageWatchdog, not an isolated callback copy.
        // The original retainAll occurs only after requested-list delivery, under mLock.
        let desired = {
            let supported: BTreeSet<Option<&str>> = supported_packages.iter()
                .map(|package| package.package_name.as_deref()).collect();
            let mut desired = lock_unpoisoned(&desired);
            desired.retain(|package| supported.contains(&package.as_deref()));
            desired.clone()
        };
        let packages = packages.ok_or_else(context_service::null_dereference_failure)?;
        // Original iterates the returned List, including duplicate entries, when cancelling.
        for package in packages.iter().filter(|package| !desired.contains(*package)) {
            self.explicit_act(package.as_deref(), false)?;
        }
        for package in desired.iter().filter(|package| !packages.contains(*package)) {
            self.explicit_act(package.as_deref(), true)?;
        }
        if desired.is_empty() {
            self.unbind_explicit(binding_generation)?;
        }
        Ok(())
    }

    fn explicit_act(self: &Arc<Self>, package: Option<&str>, request: bool)
        -> Result<(), PackageWatchdogError> {
        let _controller = self.controller_lock.enter();
        let remote = {
            let state = lock_unpoisoned(&self.state);
            if !state.explicit.enabled { return Ok(()); }
            state.explicit.remote.clone()
        };
        let Some(remote) = remote else { self.bind_explicit()?; return Ok(()); };
        let result = if request { remote.request(package) } else { remote.cancel(package) };
        if let Err(error) = result {
            if !error.is_remote_transport_failure() { return Err(error.into()); }
            self.record_diagnostic(format!("{} explicit health check for {package:?}: {error}",
                if request { "request" } else { "cancel" }));
        }
        Ok(())
    }

    fn apply_supported_packages(self: &Arc<Self>, packages: &[SupportedPackage]) {
        let _policy = self.policy_lock.enter();
        let supported: BTreeMap<Option<&str>, i64> = packages
            .iter()
            .map(|package| {
                (
                    package.package_name.as_deref(),
                    package.health_check_timeout_millis,
                )
            })
            .collect();
        let changed = {
            let mut state = lock_unpoisoned(&self.state);
            let mut changed = false;
            for observer in &mut state.observers {
                for package in &mut observer.record.packages {
                    let old = package.health_check_state;
                    if let Some(timeout) = supported.get(&package.name.as_deref()) {
                        package.set_health_check_active(*timeout);
                    } else {
                        package.pass_health_check();
                    }
                    changed |= old != package.health_check_state;
                }
            }
            changed
        };
        if changed {
            self.sync_state();
        }
    }

    fn health_check_passed(self: &Arc<Self>, package_name: &str) {
        let _policy = self.policy_lock.enter();
        let changed = {
            let mut state = lock_unpoisoned(&self.state);
            let mut changed = false;
            for observer in &mut state.observers {
                if let Some(package) = observer.record.package_mut(package_name) {
                    let old = package.health_check_state;
                    package.pass_health_check();
                    changed |= old != package.health_check_state;
                }
            }
            changed
        };
        if changed {
            self.sync_state();
        }
    }

    fn update_configs(self: &Arc<Self>) -> Result<(), PackageWatchdogError> {
        let _policy = self.policy_lock.enter();
        let failure_count = self.device_config.get_int(
            DEVICE_CONFIG_NAMESPACE_ROLLBACK,
            PROPERTY_WATCHDOG_TRIGGER_FAILURE_COUNT,
            DEFAULT_TRIGGER_FAILURE_COUNT as i32,
        )?;
        lock_unpoisoned(&self.state).trigger_failure_count = if failure_count <= 0 {
            DEFAULT_TRIGGER_FAILURE_COUNT
        } else {
            failure_count as usize
        };
        let failure_duration = self.device_config.get_int(
            DEVICE_CONFIG_NAMESPACE_ROLLBACK,
            PROPERTY_WATCHDOG_TRIGGER_DURATION_MILLIS,
            DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS as i32,
        )?;
        lock_unpoisoned(&self.state).trigger_failure_duration_millis = if failure_duration <= 0 {
            DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS
        } else {
            failure_duration as i64
        };
        let enabled = self.device_config.get_boolean(DEVICE_CONFIG_NAMESPACE_ROLLBACK,
            PROPERTY_WATCHDOG_EXPLICIT_HEALTH_CHECK_ENABLED, true)?;
        {
            let mut state = lock_unpoisoned(&self.state);
            state.explicit.enabled = enabled;
            state.sync_required = true;
        }
        // setExplicitHealthCheckEnabled always syncs, including an unchanged value.
        self.sync_state();
        Ok(())
    }

    fn native_crash_poll(self: &Arc<Self>) {
        let should_poll = {
            let mut state = lock_unpoisoned(&self.state);
            if !state.boot_completed || state.native_crash_polls_remaining <= 0 {
                return;
            }
            state.native_crash_polls_remaining -= 1;
            state.native_crash_polls_remaining
        };
        match self
            .system_properties
            .get_string(PROP_UPDATABLE_CRASHING, "")
        {
            Ok(value) if value == "1" => {
                let _ = self.send_long(
                    LongEvent::PackageFailure(Vec::new(), FailureReason::NativeCrash),
                    0,
                );
            }
            Ok(_) if should_poll > 0 => self.send_short(
                ShortEvent::NativeCrashPoll,
                WHAT_NATIVE_CRASH_POLL,
                NATIVE_CRASH_POLLING_INTERVAL_MILLIS,
            ),
            Ok(_) => {}
            Err(error) => {
                self.record_diagnostic(format!(
                    "read {PROP_UPDATABLE_CRASHING} during native-crash poll: {error}"
                ));
                if should_poll > 0 {
                    self.send_short(
                        ShortEvent::NativeCrashPoll,
                        WHAT_NATIVE_CRASH_POLL,
                        NATIVE_CRASH_POLLING_INTERVAL_MILLIS,
                    );
                }
            }
        }
    }

    fn note_boot(&self) -> Result<(), PackageWatchdogError> {
        // Same PackageWatchdog.mLock used by registration/other policy entrances. No state
        // Mutex borrow crosses observer callbacks; same-thread monitor reentry remains legal.
        let _policy = self.policy_lock.enter();
        #[cfg(target_os = "android")]
        self.read_mitigation_metadata()?;
        #[cfg(not(target_os = "android"))]
        if let Err(error) = self.read_mitigation_metadata() {
            self.record_diagnostic(error.to_string());
        }
        let now = self.clock.uptime_millis();
        if now.wrapping_sub(self.system_properties.get_i64(PROP_RESCUE_BOOT_START, 0)?) < 0 {
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                "PackageWatchdog", "Window was less than zero. Resetting start to current time.");
            self.set_start_property(PROP_RESCUE_BOOT_START, now)?;
            self.set_start_property(PROP_BOOT_MITIGATION_START, now)?;
        }
        if now.wrapping_sub(self.system_properties.get_i64(PROP_BOOT_MITIGATION_START, 0)?)
            > DEFAULT_DEESCALATION_WINDOW_MILLIS {
            self.system_properties
                .set(PROP_BOOT_MITIGATION_COUNT, "0")?;
            self.set_start_property(PROP_BOOT_MITIGATION_START, now)?;
        }
        let window = now.wrapping_sub(self.system_properties.get_i64(PROP_RESCUE_BOOT_START, 0)?);
        let boot_loop = if window >= DEFAULT_BOOT_LOOP_TRIGGER_WINDOW_MILLIS {
            self.system_properties.set(PROP_RESCUE_BOOT_COUNT, "1")?;
            self.set_start_property(PROP_RESCUE_BOOT_START, now)?;
            false
        } else {
            let count = self
                .system_properties
                .get_i32(PROP_RESCUE_BOOT_COUNT, 0)?
                .wrapping_add(1);
            self.system_properties
                .set(PROP_RESCUE_BOOT_COUNT, &count.to_string())?;
            use native_framework::native_event_log_client::{write_event_array, EventItem};
            write_event_array(2900, Some(&[EventItem::Int32(0), EventItem::Int32(count), EventItem::Int64(window)]));
            count >= DEFAULT_BOOT_LOOP_TRIGGER_COUNT
        };
        if !boot_loop {
            return Ok(());
        }
        self.set_start_property(PROP_RESCUE_BOOT_START, 0)?;
        self.system_properties.set(PROP_RESCUE_BOOT_COUNT, "0")?;
        let mitigation_count = self
            .system_properties
            .get_i32(PROP_BOOT_MITIGATION_COUNT, 0)?
            .wrapping_add(1);
        let mut selected: Option<(ObserverImpact, Arc<dyn PackageHealthObserver>)> = None;
        for observer in self.registered_observers() {
            match observer.on_boot_loop(mitigation_count)? {
                ObserverImpact::None => {}
                impact if selected.as_ref().map_or(true, |current| impact < current.0) => {
                    selected = Some((impact, observer));
                }
                _ => {}
            }
        }
        if let Some((_, observer)) = selected {
            self.system_properties
                .set(PROP_BOOT_MITIGATION_COUNT, &mitigation_count.to_string())?;
            #[cfg(target_os = "android")]
            self.save_mitigation_metadata(mitigation_count)?;
            #[cfg(not(target_os = "android"))]
            if let Err(error) = self.save_mitigation_metadata(mitigation_count) {
                self.record_diagnostic(error);
            }
            observer.execute_boot_loop_mitigation(mitigation_count)?;
        }
        Ok(())
    }

    fn set_start_property(&self, property: &str, start: i64) -> Result<(), PackageWatchdogError> {
        let now = self.clock.uptime_millis();
        self.system_properties
            .set(property, &start.clamp(0, now).to_string())
    }

    #[cfg(target_os = "android")]
    fn read_mitigation_metadata(&self) -> Result<(), PackageWatchdogError> {
        use native_file_path_client::{FilePath, OperationError};
        fn failure(error: OperationError) -> PackageWatchdogError {
            Box::new(match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            })
        }
        let path = self.mitigation_metadata.to_str().ok_or_else(|| std::io::Error::new(
            std::io::ErrorKind::Unsupported, "BootThreshold metadata pathname has no UTF-16 projection"))?;
        let path = FilePath::new(Some(&path.to_utf16_vec()))
            .map_err(|error| failure(error.into()))?;
        // File.exists is outside original readMitigationCountFromMetadata's try(Exception).
        if !path.exists().map_err(|error| failure(error.into()))? { return Ok(()); }
        Err(Box::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "selected BootThreshold metadata FileReader/BufferedReader is not paired")))
    }

    #[cfg(not(target_os = "android"))]
    fn read_mitigation_metadata(&self) -> Result<(), PackageWatchdogError> {
        if !self.mitigation_metadata.exists() {
            return Ok(());
        }
        let contents = fs::read_to_string(&self.mitigation_metadata)?;
        let count = contents
            .lines()
            .next()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "mitigation metadata is empty"))?
            .parse::<i32>()?;
        self.system_properties
            .set(PROP_BOOT_MITIGATION_COUNT, &count.to_string())?;
        fs::remove_file(&self.mitigation_metadata).map_err(Into::into)
    }

    #[cfg(target_os = "android")]
    fn save_mitigation_metadata(&self, _: i32) -> Result<(), PackageWatchdogError> {
        // Only a selected positive mitigation reaches this FileWriter/TWR branch. No local
        // fs::write/create_dir_all substitute, fake success or silent Exception catch.
        Err(Box::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "selected BootThreshold mitigation metadata FileWriter is not paired")))
    }

    #[cfg(not(target_os = "android"))]
    fn save_mitigation_metadata(&self, mitigation_count: i32) -> Result<(), String> {
        if let Some(parent) = self.mitigation_metadata.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("create mitigation metadata directory: {error}"))?;
        }
        fs::write(&self.mitigation_metadata, mitigation_count.to_string())
            .map_err(|error| format!("write mitigation metadata: {error}"))
    }

    fn write_now(self: &Arc<Self>) -> Result<(), String> {
        self.long.handler().remove_messages(WHAT_SAVE);
        let nonempty = !lock_unpoisoned(&self.state).observers.is_empty();
        if !nonempty {
            return Ok(());
        }
        self.prune_for_shutdown();
        self.save_snapshot().map_err(|error| error.to_string())
    }

    fn prune_for_shutdown(self: &Arc<Self>) {
        let now = self.clock.uptime_millis();
        let failures = {
            let mut state = lock_unpoisoned(&self.state);
            let elapsed = if state.uptime_at_last_state_sync == 0 {
                0
            } else {
                now.saturating_sub(state.uptime_at_last_state_sync)
            };
            if elapsed <= 0 {
                Vec::new()
            } else {
                let mut failures = Vec::new();
                for observer in &mut state.observers {
                    let mut failed_names = Vec::new();
                    for package in &mut observer.record.packages {
                        let old = package.health_check_state;
                        let new = package.handle_elapsed_time(elapsed);
                        if old != HealthCheckState::Failed && new == HealthCheckState::Failed {
                            if let Some(name) = package.name.clone() { failed_names.push(name); }
                        }
                    }
                    observer
                        .record
                        .packages
                        .retain(|package| !package.expired());
                    if let Some(endpoint) = observer.endpoint.clone() {
                        if !failed_names.is_empty() {
                            failures.push((endpoint, failed_names));
                        }
                    }
                }
                state.observers.retain(|observer| {
                    !observer.record.packages.is_empty()
                        || observer
                            .endpoint
                            .as_ref()
                            .map_or(false, |endpoint| endpoint.is_persistent())
                });
                failures
            }
        };
        for (observer, package_names) in failures {
            let _ = self.send_long(
                LongEvent::ExplicitFailures {
                    observer,
                    package_names,
                },
                0,
            );
        }
    }

    fn save_snapshot(&self) -> Result<(), PackageWatchdogError> {
        let _policy = self.policy_lock.enter();
        let observers = lock_unpoisoned(&self.state)
            .observers
            .iter()
            .map(|observer| observer.record.clone())
            .collect::<Vec<_>>();
        self.store.write(&observers, || self.clock.uptime_millis())
    }

    fn send_short(&self, event: ShortEvent, what: i32, delay_millis: u64) {
        let result = if delay_millis == 0 {
            self.short.send(
                event,
                MessageOptions {
                    what,
                    ..MessageOptions::default()
                },
            )
        } else {
            self.short.send_delayed(
                event,
                delay_millis,
                MessageOptions {
                    what,
                    ..MessageOptions::default()
                },
            )
        };
        if let Err(error) = result {
            self.record_diagnostic(format!(
                "short Handler rejected PackageWatchdog event: {error}"
            ));
        }
    }

    fn send_long(&self, event: LongEvent, what: i32) -> Result<(), String> {
        self.long
            .send(
                event,
                MessageOptions {
                    what,
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| format!("long Handler rejected PackageWatchdog event: {error}"))
    }

    fn record_diagnostic(&self, diagnostic: String) {
        lock_unpoisoned(&self.state).diagnostics.push(diagnostic);
    }
}

struct ExplicitConnectionCallbacks {
    owner: Weak<Inner>,
    generation: u64,
}

struct LongDispatcher(Weak<Inner>);
struct ShortDispatcher(Weak<Inner>);
impl TypedEventDispatcher<ShortEvent> for ShortDispatcher {
    fn dispatch(&self, event: ShortEvent) { let _ = self.try_dispatch(event); }
    fn try_dispatch(&self, event: ShortEvent) -> Result<(), CallbackFailure> {
        match self.0.upgrade() { Some(inner) => inner.handle_short(event), None => Ok(()) }
    }
}
impl TypedEventDispatcher<LongEvent> for LongDispatcher {
    fn dispatch(&self, event: LongEvent) {
        let _ = self.try_dispatch(event);
    }
    fn try_dispatch(&self, event: LongEvent) -> Result<(), CallbackFailure> {
        match self.0.upgrade() {
            Some(inner) => inner.handle_long(event),
            None => Ok(()),
        }
    }
}

impl ExplicitHealthCheckConnectionCallbacks for ExplicitConnectionCallbacks {
    fn on_connected(&self, remote: Arc<dyn ExplicitHealthCheckRemote>) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() {
            return owner.explicit_connected(self.generation, remote).map_err(callback_failure);
        }
        Ok(())
    }

    fn on_disconnected(&self) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() {
            let _controller = owner.controller_lock.enter();
            lock_unpoisoned(&owner.state).explicit.remote = None;
        }
        Ok(())
    }

    fn on_binding_died(&self) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() {
            return owner.explicit_binding_died(self.generation).map_err(callback_failure);
        }
        Ok(())
    }

    fn on_null_binding(&self) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() {
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "ExplicitHealthCheckController",
                "Explicit health check service binding is null??", None);
            owner.record_diagnostic("Explicit health check service binding is null??".to_owned());
        }
        Ok(())
    }
}

fn callback_failure(error: PackageWatchdogError) -> CallbackFailure {
    let error = match error.downcast::<binder::Status>() {
        Ok(status) => return match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(status) => CallbackFailure::new(status),
        }, Err(error) => error,
    };
    let error = match error.downcast::<native_framework::native_activity_thread_runtime::ContextBindError>() {
        Ok(error) => return (*error).into_callback_failure(), Err(error) => error,
    };
    let error = match error.downcast::<native_framework::native_activity_thread_runtime::ContextUnbindError>() {
        Ok(error) => return (*error).into_callback_failure(), Err(error) => error,
    };
    match error.downcast::<CallbackFailure>() {
        Ok(error) => *error, Err(error) => CallbackFailure::from_boxed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impact_order_matches_api34_numeric_priority() {
        assert!(ObserverImpact::Low < ObserverImpact::Medium30);
        assert!(ObserverImpact::Medium70 < ObserverImpact::High);
        assert_eq!(ObserverImpact::None as i32, 0);
    }

    #[test]
    fn default_policy_constants_match_api34() {
        assert_eq!(DEFAULT_TRIGGER_FAILURE_COUNT, 5);
        assert_eq!(DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS, 60_000);
        assert_eq!(DEFAULT_OBSERVING_DURATION_MILLIS, 172_800_000);
    }
}
