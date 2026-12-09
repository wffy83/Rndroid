// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleController runtime slice exercised by Package and Domain verification.
//!
//! This is staged construction of the original DeviceIdle owner, not a verifier-local list. It
//! retains the same app-id/end-time authority, AppSchedulingModuleThread timeout behavior and
//! cross-owner effects as API 34. onStart/phase500 construct and retain their original Alarm,
//! sensor and callback dependencies; enabled deep/light idle and measurement remain explicit
//! gates rather than being inferred from construction or the default-disabled resource branch.

#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_device_idle::DeviceIdleError;
use crate::native_device_idle::model::{
    app_id_from_uid, sorted_ids, AllowlistSnapshot, DeepState, LightState, HandlerEvent, TemporaryAllowlistOutcome,
    DirectTemporaryAllowlistRequest, TemporaryAllowlistRequest,
    REASON_DENIED, REASON_PUSH_MESSAGING_OVER_QUOTA, TEMPORARY_ALLOW_LIST_TYPE_NONE,
    REASON_DOMAIN_VERIFICATION_V1, REASON_DOMAIN_VERIFICATION_V2,
    REASON_UNKNOWN, SYSTEM_UID, TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED, USER_SYSTEM,
};
use crate::native_device_idle::persistence::{ConfigEntry, DeviceIdleConfigStore, EntryFailure};
use crate::native_device_idle::published_array::PublishedAppIdArray;
use crate::native_device_idle::{same_temp_listener, TempAllowlistListener};
use crate::native_device_idle::system_server::{
    DeviceIdleActivityManagerEffects, DeviceIdleAppStandbyEffects, DeviceIdleBatteryStatsEffects,
    DeviceIdleBroadcastEffects, DeviceIdleClock, DeviceIdleDiagnostics, DeviceIdleHandlerEffects,
    DeviceIdleNetworkPolicyEffects, DeviceIdlePackageEffects, DeviceIdlePowerEffects,
    DeviceIdleSystemConfigEffects,
};
use native_monitor_client::Monitor;
use binder::{ExceptionCode, SpIBinder, Status, StatusCode};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const INVALID_UID: i32 = -1;

#[derive(Clone, Debug)]
struct TempEntry {
    end_elapsed_millis: i64,
    initial_reason: Option<String>,
}

struct State {
    // Original ArrayMap collision-run insertion order; numeric app-ID snapshots do not
    // expose it, but the original Binder String[] query does.
    permanent_order: [BTreeMap<String, u64>; 3],
    system_except_idle: BTreeMap<String, i32>,
    system_all: BTreeMap<String, i32>,
    removed_system: BTreeMap<String, i32>,
    user_all: BTreeMap<String, i32>,
    temporary: BTreeMap<i32, TempEntry>,
    // These are the original LocalService int[] identities, not reconstructed query copies.
    user_app_id_array: Arc<PublishedAppIdArray>,
    temp_app_id_array: Arc<PublishedAppIdArray>,
    max_temp_app_allowlist_duration_millis: i64,
    temp_allowlist_change_listeners: Vec<TempAllowlistListener>,
    // Original DeviceIdleController fields, shared with the phase500 callback path. These
    // start in STATE_ACTIVE=0/LIGHT_STATE_ACTIVE=0; no second full-runtime state is created.
    deep_state: DeepState,
    light_state: LightState,
    alarms_active: bool,
    jobs_active: bool,
    active_idle_op_count: i32,
    deep_enabled: bool,
    light_enabled: bool,
    screen_on: bool,
    screen_locked: bool,
    charging: bool,
    network_connected: bool,
    quick_doze_activated: bool,
    quick_doze_activated_while_idling: bool,
    force_idle: bool,
    active_reason: i32,
}

impl State {
    fn pending_maintenance_exit(&self) -> Option<UnimplementedMaintenanceExit> {
        // Original isOpsInactiveLocked, shared by setJobsActive and setAlarmsActive.
        (self.active_idle_op_count <= 0 && !self.jobs_active && !self.alarms_active
            && (self.deep_state == DeepState::IdleMaintenance
                || self.light_state == LightState::IdleMaintenance))
            .then_some(UnimplementedMaintenanceExit { deep: self.deep_state, light: self.light_state })
    }
    fn rebuild_temp_array(&mut self) {
        let ids = self.temporary.keys().copied().collect::<Vec<_>>();
        if !self.temp_app_id_array.rewrite_if_same_len(&ids) {
            self.temp_app_id_array = PublishedAppIdArray::new(ids);
        }
    }
}

#[derive(Debug)]
struct UnimplementedMaintenanceExit { deep: DeepState, light: LightState }
impl std::fmt::Display for UnimplementedMaintenanceExit {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "DeviceIdle maintenance exit is not implemented for {:?}/{:?}", self.deep, self.light)
    }
}
impl std::error::Error for UnimplementedMaintenanceExit {}

#[derive(Debug)]
struct UnimplementedIdleOperation(&'static str);
impl std::fmt::Display for UnimplementedIdleOperation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "DeviceIdle original {} path is not implemented in this registered stage", self.0)
    }
}
impl std::error::Error for UnimplementedIdleOperation {}

// Retain pre-existing diagnostic-only producers honestly; do not fabricate a Throwable from
// their strings. Actual new Framework failures below use their existing typed transfer.
fn diagnostic_failure(message: String) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

struct PhaseReceiver(Arc<Runtime>, bool);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for PhaseReceiver {
    fn on_receive(&mut self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.0.receive(delivery, self.1).map_err(Into::into)
    }
}
struct PhaseScreenObserver(Arc<Runtime>);
impl crate::native_device_idle::DeviceIdleScreenObserver for PhaseScreenObserver {
    fn on_awake_state_changed(&self, _: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }
    fn on_keyguard_state_changed(&self, showing: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        let active = {
            let mut state = self.0.lock_state();
            if state.screen_locked == showing { return Ok(()); }
            state.screen_locked = showing;
            let active = state.screen_on && !state.force_idle && !showing;
            if active { state.active_reason = 4; } // ACTIVE_REASON_UNLOCKED
            active
        };
        if active { self.0.become_active("unlocked")?; }
        Ok(())
    }
}
struct PhaseLowPowerListener(Arc<Runtime>);
impl power_manager_internal::LowPowerModeListener for PhaseLowPowerListener {
    fn on_low_power_mode_changed(&self, state: power_manager_internal::LowPowerState)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        self.0.update_quick_doze(state.battery_saver_enabled)
    }
}
struct PhaseAnyMotionCallback(Arc<Runtime>);
impl crate::native_device_idle::AnyMotionDeviceIdleCallback for PhaseAnyMotionCallback {
    fn on_any_motion_result(&self, _: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        // The real constructor registers no measurement. Reaching this consumer requires
        // the original measurement/idle path, not an empty successful callback.
        let _monitor = self.0.monitor.enter();
        Err(native_handler_runtime::CallbackFailure::new(UnimplementedIdleOperation("any-motion result")))
    }
}

/// Real owners reached by DeviceIdle's Package/Domain verification allowlist path.
pub struct NativeDeviceIdleVerificationAllowlistDependencies {
    /// Monotonic elapsed-realtime source.
    pub clock: Arc<dyn DeviceIdleClock>,
    /// DeviceIdle Handler on the process-shared AppSchedulingModuleThread Looper.
    pub handler: Arc<dyn DeviceIdleHandlerEffects>,
    /// Live Package queries.
    pub package: Arc<dyn DeviceIdlePackageEffects>,
    /// Boot-stable permanent power allowlists.
    pub system_config: Arc<dyn DeviceIdleSystemConfigEffects>,
    /// AMS allowlist effects.
    pub activity_manager: Arc<dyn DeviceIdleActivityManagerEffects>,
    /// PowerManager allowlist effects.
    pub power: Arc<dyn DeviceIdlePowerEffects>,
    /// NetworkPolicy temporary-list deltas.
    pub network_policy: Arc<dyn DeviceIdleNetworkPolicyEffects>,
    /// BatteryStats history notes.
    pub battery_stats: Arc<dyn DeviceIdleBatteryStatsEffects>,
    /// AppStandby complete exemption arrays.
    pub app_standby: Arc<dyn DeviceIdleAppStandbyEffects>,
    /// Registered-only temporary-list changed broadcast.
    pub broadcasts: Arc<dyn DeviceIdleBroadcastEffects>,
    /// Non-fatal diagnostics.
    pub diagnostics: Arc<dyn DeviceIdleDiagnostics>,
}

/// Boot inputs for the verification allowlist path of the DeviceIdle owner.
pub struct NativeDeviceIdleVerificationAllowlistConfiguration {
    /// Existing `/data/system/deviceidle.xml` path.
    pub config_file: PathBuf,
}

struct Runtime {
    dependencies: NativeDeviceIdleVerificationAllowlistDependencies,
    configuration: NativeDeviceIdleVerificationAllowlistConfiguration,
    system_services: Arc<crate::native_device_idle::phase500::SystemServicesFields>,
    constants: Mutex<Option<Arc<Mutex<crate::native_device_idle::constants::Constants>>>>,
    // Original EmergencyCallListener volatile field; its writes precede DeviceIdle.this.
    emergency_call_active: AtomicBool,
    /// AOSP DeviceIdleController.this monitor. External owner calls retain this recursive lock;
    /// the short State borrow must never cross a callback or final-reference release.
    monitor: Monitor,
    ready: AtomicBool,
    state: Mutex<State>,
}

/// Unpublished staged DeviceIdle owner.
pub struct UnpublishedNativeDeviceIdleVerificationAllowlistOwner {
    runtime: Arc<Runtime>,
    published: Arc<AtomicBool>,
    binder: Arc<Mutex<Option<SpIBinder>>>,
}

/// Published staged DeviceIdle owner for the current verification path.
#[derive(Clone)]
pub struct NativeDeviceIdleVerificationAllowlistOwner {
    runtime: Arc<Runtime>,
    published: Arc<AtomicBool>,
    binder: Arc<Mutex<Option<SpIBinder>>>,
}

/// The original BinderService retains this staged owner's same allowlist authority.
#[derive(Clone)]
pub(in crate::native_device_idle) struct VerificationDeviceIdleBinderService {
    runtime: Weak<Runtime>,
}

impl VerificationDeviceIdleBinderService {
    pub(in crate::native_device_idle) fn app_ids(&self, including_idle: bool) -> binder::Result<Vec<i32>> {
        let runtime = self.runtime.upgrade().ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        let _monitor = runtime.monitor.enter();
        let state = runtime.lock_state();
        let values = snapshot(&state);
        Ok(if including_idle { values.all_app_ids } else { values.except_idle_app_ids })
    }

    pub(in crate::native_device_idle) fn full_allowlist(&self, caller: crate::native_device_idle::BinderCaller, including_idle: bool)
        -> binder::Result<Vec<String>> {
        let runtime = self.runtime.upgrade().ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        let names = {
            let _monitor = runtime.monitor.enter();
            let state = runtime.lock_state();
            let sorted = |map: &BTreeMap<String, i32>, index: usize| {
                let mut names = map.keys().cloned().collect::<Vec<_>>();
                names.sort_by_key(|name| (crate::native_device_idle::runtime::java_string_hash(name),
                    state.permanent_order[index][name]));
                names
            };
            let mut names = if including_idle { sorted(&state.system_all, 1) }
                else { sorted(&state.system_except_idle, 0) };
            names.extend(sorted(&state.user_all, 2));
            names
        };
        // No owner monitor remains held across PackageManagerInternal.filterAppAccess.
        let mut visible = Vec::with_capacity(names.len());
        for name in names {
            let package = runtime.system_services.package_manager_internal()
                .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                    Some("mPackageManagerInternal was null")))?;
            if !package.filter_app_access(&name, caller.uid, caller.user_id)? {
                visible.push(name);
            }
        }
        Ok(visible)
    }
}

/// Trusted `DeviceIdleInternal` surface used by Package and Domain verification.
#[derive(Clone)]
pub struct NativeDeviceIdleVerificationAllowlistLocalService {
    runtime: Arc<Runtime>,
    published: Arc<AtomicBool>,
}

/// The second LocalService published by this same DeviceIdle owner during onStart.
#[derive(Clone)]
pub(in crate::native_device_idle) struct NativeDeviceIdleVerificationPowerAllowlistLocalService {
    runtime: Arc<Runtime>,
    published: Arc<AtomicBool>,
}

/// Callbacks delivered on DeviceIdle's existing AppSchedulingModuleThread Handler.
#[derive(Clone)]
pub struct NativeDeviceIdleVerificationAllowlistCallbacks {
    runtime: Weak<Runtime>,
    published: Arc<AtomicBool>,
}

/// Composes exactly one staged instance of DeviceIdle's verification allowlist authority.
pub fn compose_native_device_idle_verification_allowlist(
    dependencies: NativeDeviceIdleVerificationAllowlistDependencies,
    configuration: NativeDeviceIdleVerificationAllowlistConfiguration,
    construction: crate::native_device_idle::DeviceIdleSystemServicesConstruction,
) -> Result<UnpublishedNativeDeviceIdleVerificationAllowlistOwner, native_handler_runtime::CallbackFailure> {
    let system_services = Arc::new(crate::native_device_idle::phase500::SystemServicesFields::new(construction)?);
    Ok(UnpublishedNativeDeviceIdleVerificationAllowlistOwner {
        runtime: Arc::new(Runtime {
            dependencies, configuration, system_services, monitor: Monitor::new(),
            ready: AtomicBool::new(false), emergency_call_active: AtomicBool::new(false),
            constants: Mutex::new(None),
            state: Mutex::new(State {
                permanent_order: std::array::from_fn(|_| BTreeMap::new()),
                system_except_idle: BTreeMap::new(), system_all: BTreeMap::new(),
                removed_system: BTreeMap::new(),
                user_all: BTreeMap::new(), temporary: BTreeMap::new(),
                user_app_id_array: PublishedAppIdArray::new(Vec::new()),
                temp_app_id_array: PublishedAppIdArray::new(Vec::new()),
                max_temp_app_allowlist_duration_millis: 0,
                temp_allowlist_change_listeners: Vec::new(),
                deep_state: DeepState::Active, light_state: LightState::Active, alarms_active: false,
                jobs_active: false, active_idle_op_count: 0,
                deep_enabled: false, light_enabled: false, screen_on: true, screen_locked: false,
                charging: true, network_connected: true, quick_doze_activated: false,
                quick_doze_activated_while_idling: false, force_idle: false, active_reason: 0,
            }),
        }),
        published: Arc::new(AtomicBool::new(false)),
        binder: Arc::new(Mutex::new(None)),
    })
}
impl UnpublishedNativeDeviceIdleVerificationAllowlistOwner {
    /// Completes the one local-service publication edge without publishing unrelated D06 APIs.
    pub fn mark_published(self) -> NativeDeviceIdleVerificationAllowlistOwner {
        self.published.store(true, Ordering::Release);
        NativeDeviceIdleVerificationAllowlistOwner {
            runtime: self.runtime,
            published: self.published,
            binder: self.binder,
        }
    }
}

impl NativeDeviceIdleVerificationAllowlistOwner {
    /// Original onStart's publication into the process-wide LocalServices registry.
    pub fn publish_local_service(&self)
        -> Result<(), native_framework::native_local_services::DuplicateService> {
        crate::native_device_idle::local_service::publish(self.local_service())
    }

    /// Original phase500 path. All prelude/registration calls retain DeviceIdle.this; only
    /// getActiveNetworkInfo is performed outside it, after selecting the Context manager.
    pub fn on_system_services_ready(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.runtime.on_system_services_ready()
    }

    /// Original onStart initialization before this stage's LocalService publication.
    pub fn on_start(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.runtime.on_start()?;
        // AOSP constructs mBinderService and publishes it before either LocalService.
        // Retain it on this outer owner, not Runtime: Binder already retains Runtime and a
        // Runtime->Binder edge would create a permanent Rust reference cycle.
        let binder = crate::native_device_idle::binder_transport::new_verification_binder(
            VerificationDeviceIdleBinderService { runtime: Arc::downgrade(&self.runtime) });
        *self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(binder.clone());
        native_framework_service_manager::add_service(crate::native_device_idle::DEVICE_IDLE_SERVICE_NAME,
            binder).map_err(native_handler_runtime::CallbackFailure::new)?;
        self.publish_local_service().map_err(native_handler_runtime::CallbackFailure::new)?;
        crate::native_device_idle::local_service::publish_power_staged(
            NativeDeviceIdleVerificationPowerAllowlistLocalService {
                runtime: Arc::clone(&self.runtime),
                published: Arc::clone(&self.published),
            }).map_err(native_handler_runtime::CallbackFailure::new)
    }
    /// Returns the trusted Package/Domain `DeviceIdleInternal` surface.
    pub fn local_service(&self) -> NativeDeviceIdleVerificationAllowlistLocalService {
        NativeDeviceIdleVerificationAllowlistLocalService {
            runtime: Arc::clone(&self.runtime),
            published: Arc::clone(&self.published),
        }
    }

    /// Returns callbacks for the exact Handler used by this staged owner.
    pub fn callbacks(&self) -> NativeDeviceIdleVerificationAllowlistCallbacks {
        NativeDeviceIdleVerificationAllowlistCallbacks {
            runtime: Arc::downgrade(&self.runtime),
            published: Arc::clone(&self.published),
        }
    }

}

impl NativeDeviceIdleVerificationAllowlistLocalService {
    /// Returns the original user-only permanent array published by onStart.
    pub(in crate::native_device_idle) fn user_app_id_array(&self)
        -> Result<Arc<PublishedAppIdArray>, String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        Ok(Arc::clone(&self.runtime.lock_state().user_app_id_array))
    }

    /// Returns the original temporary array identity, shared across same-length rewrites.
    pub(in crate::native_device_idle) fn temporary_app_id_array(&self)
        -> Result<Arc<PublishedAppIdArray>, String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        Ok(Arc::clone(&self.runtime.lock_state().temp_app_id_array))
    }

    /// Original LocalService.setAlarmsActive, also callable before phase500. It always assigns
    /// the original field; false only progresses a real maintenance state. Current deployed
    /// auto-power modes are disabled and both states stay Active, with no clock/alarm effect.
    /// Maintenance progression remains explicit, not silently treated as completed behavior.
    pub fn set_alarms_active(&self, active: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.runtime.monitor.enter();
        let maintenance = {
            let mut state = self.runtime.lock_state();
            state.alarms_active = active;
            if active { None } else { state.pending_maintenance_exit() }
        };
        match maintenance {
            None => Ok(()),
            Some(cause) => Err(native_handler_runtime::CallbackFailure::new(cause)),
        }
    }

    /// Original setJobsActive assigns even before phase500; inactive work checks maintenance
    /// under the same monitor. It never borrows JobScheduler's pending queue as its own state.
    pub fn set_jobs_active(&self, active: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.runtime.monitor.enter();
        let maintenance = {
            let mut state = self.runtime.lock_state();
            state.jobs_active = active;
            if active { None } else { state.pending_maintenance_exit() }
        };
        match maintenance {
            None => Ok(()),
            Some(cause) => Err(native_handler_runtime::CallbackFailure::new(cause)),
        }
    }

    /// DeviceIdleInternal.isAppOnWhitelist reads the complete permanent app-id array under
    /// DeviceIdleController's monitor. The onStart restore populated these system/user maps
    /// before this LocalService was published; temporary entries do not count.
    pub fn is_app_on_whitelist(&self, app_id: i32) -> Result<bool, String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        let state = self.runtime.lock_state();
        Ok(snapshot(&state).all_app_ids.binary_search(&app_id).is_ok())
    }

    /// Returns PowerWhitelistManager's current complete permanent/temporary app-id projection.
    /// NetworkPolicy consumes this during its later `systemReady` initialization, preserving the
    /// original DeviceIdle -> NetworkPolicy construction cycle without host-owned list state.
    pub fn allowlist_snapshot(&self) -> Result<AllowlistSnapshot, String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        Ok(snapshot(&self.runtime.lock_state()))
    }

}

impl NativeDeviceIdleVerificationPowerAllowlistLocalService {
    pub(in crate::native_device_idle) fn register(&self, listener: &TempAllowlistListener) -> Result<(), String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        let mut state = self.runtime.lock_state();
        if !state
            .temp_allowlist_change_listeners
            .iter()
            .any(|registered| same_temp_listener(registered, listener))
        {
            state.temp_allowlist_change_listeners.push(listener.clone());
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn unregister(&self, listener: &TempAllowlistListener) -> Result<(), String> {
        require_published(&self.published)?;
        let _monitor = self.runtime.monitor.enter();
        let removed = {
            let mut state = self.runtime.lock_state();
            let (retained, removed): (Vec<_>, Vec<_>) = state
                .temp_allowlist_change_listeners
                .drain(..)
                .partition(|registered| !same_temp_listener(registered, listener));
            state.temp_allowlist_change_listeners = retained;
            removed
        };
        // A final cross-image reference can reenter this owner. Release under its original
        // recursive monitor, never while holding the short non-recursive State borrow.
        drop(removed);
        Ok(())
    }
}

impl NativeDeviceIdleVerificationAllowlistLocalService {
    /// Resolves and adds or extends one package temporary exemption.
    pub fn add_power_save_temp_allowlist_app(
        &self,
        request: TemporaryAllowlistRequest,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        require_published(&self.published)?;
        self.runtime.require_ready()?;
        let Some(uid) = self
            .runtime
            .dependencies
            .package
            .package_uid(&request.package_name, request.user_id)?
        else {
            return Ok(None);
        };
        self.runtime.add(DirectTemporaryAllowlistRequest {
            uid, calling_uid: request.calling_uid, duration_millis: request.duration_millis,
            temp_allowlist_type: request.temp_allowlist_type, sync: request.sync,
            reason_code: request.reason_code, reason: request.reason,
        }).map(Some)
    }

    /// Original DeviceIdleInternal direct-UID call; reuses this same staged runtime/list.
    pub fn add_power_save_temp_allowlist_app_direct(&self,
        request: DirectTemporaryAllowlistRequest) -> Result<TemporaryAllowlistOutcome, DeviceIdleError> {
        require_published(&self.published)?;
        self.runtime.require_ready()?;
        self.runtime.add(request)
    }

    /// Original reason override, without a new package lookup, list or readiness bit.
    pub fn temp_allowlist_type(&self, reason: i32, default_type: i32) -> Result<i32, String> {
        require_published(&self.published)?;
        match reason {
            REASON_PUSH_MESSAGING_OVER_QUOTA =>
                self.runtime.dependencies.activity_manager.push_messaging_over_quota_behavior(),
            REASON_DENIED => Ok(TEMPORARY_ALLOW_LIST_TYPE_NONE),
            _ => Ok(default_type),
        }
    }

    /// Exact trusted DomainVerification handoff for the current staged path.
    pub fn add_domain_verification_temp_allowlist(
        &self,
        request: TemporaryAllowlistRequest,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        if request.calling_uid != SYSTEM_UID
            || request.user_id != USER_SYSTEM
            || !request.sync
            || !matches!(
                request.reason_code,
                REASON_DOMAIN_VERIFICATION_V1 | REASON_DOMAIN_VERIFICATION_V2
            )
            || request.reason.as_deref() != Some("domain verification agent")
            || request.temp_allowlist_type != TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED
        {
            return Err("invalid DomainVerification DeviceIdle handoff".into());
        }
        self.add_power_save_temp_allowlist_app(request)
    }
}

impl NativeDeviceIdleVerificationAllowlistCallbacks {
    /// Dispatches only events emitted by the current DeviceIdle verification path.
    pub fn dispatch_handler(&self, event: HandlerEvent) -> Result<(), DeviceIdleError> {
        require_published(&self.published)?;
        let runtime = self.runtime.upgrade().ok_or("DeviceIdle owner was released")?;
        runtime.require_ready()?;
        match event {
            HandlerEvent::TempAllowlistTimeout { uid } => runtime.check_timeout(uid),
            HandlerEvent::ReportTempAllowlistChanged { uid, added } => {
                let listeners = {
                    let _monitor = runtime.monitor.enter();
                    runtime.lock_state().temp_allowlist_change_listeners.clone()
                };
                for listener in listeners {
                    if added {
                        listener.on_app_added(uid)?;
                    } else {
                        listener.on_app_removed(uid)?;
                    }
                }
                Ok(())
            }
            HandlerEvent::ReportNetworkPolicyTempAdded {
                app_id,
                reason_code,
                reason,
            } => runtime
                .dependencies
                .network_policy
                .on_temp_power_save_allowlist_change(app_id, true, reason_code, reason.as_deref()).map_err(Into::into),
            HandlerEvent::ReportNetworkPolicyTempRemoved { app_id } => runtime
                .dependencies
                .network_policy
                .on_temp_power_save_allowlist_change(app_id, false, REASON_UNKNOWN, None).map_err(Into::into),
            _ => Err("unrelated DeviceIdle event reached verification allowlist stage".into()),
        }
    }

    /// Applies the DeviceConfig maximum on the same DeviceIdle Handler as API 34's listener.
    pub fn update_max_temp_app_allowlist_duration_millis(
        &self,
        duration_millis: i64,
    ) -> Result<(), String> {
        require_published(&self.published)?;
        let runtime = self.runtime.upgrade().ok_or("DeviceIdle owner was released")?;
        let _monitor = runtime.monitor.enter();
        runtime
            .lock_state()
            .max_temp_app_allowlist_duration_millis = duration_millis;
        Ok(())
    }
}

impl Runtime {
    fn on_start(self: &Arc<Self>) -> Result<(), native_handler_runtime::CallbackFailure> {
        let fields = &self.system_services;
        let package = fields.context().package_manager().map_err(crate::native_device_idle::injector::status_failure)?;
        let _monitor = self.monitor.enter();
        let enabled = fields.context().context_boolean_classified(fields.resource_ids().enable_auto_power_modes)
            .map_err(crate::native_device_idle::injector::resource_failure)?;
        { let mut state = self.lock_state(); state.light_enabled = enabled; state.deep_enabled = enabled; }
        let mut except = self.dependencies.system_config.allow_in_power_save_except_idle().map_err(diagnostic_failure)?;
        // ArraySet.valueAt is signed String hash order, stable inside hash-collision runs.
        except.sort_by_key(|name| crate::native_device_idle::runtime::java_string_hash(name));
        for name in except {
            let info = package.as_ref().ok_or_else(crate::native_device_idle::phase500::null_dereference)?
                .application_package_name_and_uid(&name, 0x00100000).map_err(crate::native_device_idle::injector::status_failure)?;
            if let Some((name, uid)) = info {
                let mut state = self.lock_state();
                let next = state.permanent_order[0].len() as u64;
                state.permanent_order[0].entry(name.clone()).or_insert(next);
                state.system_except_idle.insert(name, uid % 100_000);
            }
        }
        let mut all = self.dependencies.system_config.allow_in_power_save().map_err(diagnostic_failure)?;
        all.sort_by_key(|name| crate::native_device_idle::runtime::java_string_hash(name));
        for name in all {
            let info = package.as_ref().ok_or_else(crate::native_device_idle::phase500::null_dereference)?
                .application_package_name_and_uid(&name, 0x00100000).map_err(crate::native_device_idle::injector::status_failure)?;
            if let Some((name, uid)) = info {
                let mut state = self.lock_state();
                for index in 0..2 {
                    let next = state.permanent_order[index].len() as u64;
                    state.permanent_order[index].entry(name.clone()).or_insert(next);
                }
                state.system_except_idle.insert(name.clone(), uid % 100_000);
                state.system_all.insert(name, uid % 100_000);
            }
        }
        let constants = Arc::new(Mutex::new(crate::native_device_idle::constants::Constants::new(
            fields.context(), crate::native_device_idle::constants::resource_ids())?));
        let listener_constants = constants.clone();
        let runtime = Arc::downgrade(self);
        let listener = Arc::new(move |properties: native_device_config_read::NativeDeviceConfigProperties| {
            let Some(runtime) = runtime.upgrade() else { return Ok(()) };
            let _monitor = runtime.monitor.enter();
            let max = {
                let mut constants = listener_constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                constants.apply(properties);
                constants.max_temp_duration()
            };
            runtime.lock_state().max_temp_app_allowlist_duration_millis = max;
            Ok(())
        });
        let registration = fields.device_config().register_handler_namespace_listener("device_idle",
            fields.app_scheduling_executor(), listener)
            .map_err(crate::native_device_idle::injector::status_failure)?;
        constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner).registration = Some(registration);
        let initial = fields.device_config().read_properties("device_idle", &[])
            .map_err(crate::native_device_idle::injector::status_failure)?;
        {
            let mut constants = constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            constants.apply(initial);
            self.lock_state().max_temp_app_allowlist_duration_millis = constants.max_temp_duration();
        }
        *self.constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(constants);
        // Original readConfigFileLocked clears this map before openRead, even on FNF. Each
        // accepted wl/un-wl updates the same owner immediately, before the next parser event.
        {
            let mut state = self.lock_state();
            state.user_all.clear();
            state.permanent_order[2].clear();
        }
        let store = DeviceIdleConfigStore::new(&self.configuration.config_file);
        store.read_with(
            || fields.context().package_manager().map_err(crate::native_device_idle::injector::status_failure),
            |package, entry| {
                match entry {
                    ConfigEntry::User(name) => {
                        let package = package.as_ref().ok_or_else(||
                            EntryFailure::null_pointer(crate::native_device_idle::phase500::null_dereference()))?;
                        if let Some((name, uid)) = package.application_package_name_and_uid(&name, 0x00400000)
                            .map_err(EntryFailure::from_status)? {
                            let mut state = self.lock_state();
                            let next = state.permanent_order[2].len() as u64;
                            state.permanent_order[2].entry(name.clone()).or_insert(next);
                            state.user_all.insert(name, uid % 100_000);
                        }
                    }
                    ConfigEntry::RemoveSystem(Some(name)) => {
                        let mut state = self.lock_state();
                        if let Some(app_id) = state.system_all.remove(&name) {
                            state.removed_system.insert(name, app_id);
                        }
                    }
                    ConfigEntry::RemoveSystem(None) => {}
                }
                Ok(())
            }
        )?;
        // API-34 updateWhitelistAppIdsLocked runs after readConfigFileLocked and before
        // DeviceIdleInternal is published. It replaces the user array even when unchanged.
        {
            let mut state = self.lock_state();
            state.user_app_id_array = PublishedAppIdArray::new(
                sorted_ids(state.user_all.values().copied()));
        }
        {
            let mut state = self.lock_state();
            state.network_connected = true; state.screen_on = true; state.screen_locked = false;
            state.charging = true; state.active_reason = 0;
            state.deep_state = DeepState::Active;
        }
        use native_event_log_client::EventItem;
        native_event_log_client::write_event_array(34000, Some(&[EventItem::Int32(0), EventItem::String("boot")]));
        native_trace_client::trace_counter(1 << 19, Some("DozeDeepState"), 0);
        self.lock_state().light_state = LightState::Active;
        native_event_log_client::write_event_array(34009, Some(&[EventItem::Int32(0), EventItem::String("boot")]));
        native_trace_client::trace_counter(1 << 19, Some("DozeLightState"), 0);
        Ok(())
    }

    fn on_system_services_ready(self: &Arc<Self>) -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            let fields = &self.system_services;
            fields.run_before_tracker(Arc::new(PhaseAnyMotionCallback(self.clone())))?;
            fields.run_tracker()?;
            fields.prepare_broadcast_fields()?;
            fields.register_receivers(Box::new(PhaseReceiver(self.clone(), false)),
                Box::new(PhaseReceiver(self.clone(), true)))?;
            let lists = snapshot(&self.lock_state());
            fields.set_allowlists(&lists)?;
            let power = fields.local_power()?;
            power.register_low_power_mode_observer(15, Arc::new(PhaseLowPowerListener(self.clone())))?;
            self.update_quick_doze(power.get_low_power_state(15)?.battery_saver_enabled)?;
            fields.register_screen(Arc::new(PhaseScreenObserver(self.clone())))?;
            let call_state_runtime = self.clone();
            let emergency_runtime = self.clone();
            let emergency = native_telephony_callback::TelephonyCallback::call_state_and_outgoing_emergency_call(
                move |state| call_state_runtime.on_call_state(state),
                move |_, _| emergency_runtime.on_outgoing_emergency_call());
            fields.register_emergency(emergency)?;
            let lists = snapshot(&self.lock_state());
            fields.pass_allowlists(&lists)?;
            self.update_interactivity()?;
        }
        self.update_connectivity(false)?;
        self.ready.store(true, Ordering::Release);
        Ok(())
    }

    fn wait_for_unlock(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let constants = self.constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let constants = constants.ok_or_else(crate::native_device_idle::phase500::null_dereference)?;
        let value = constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wait_for_unlock();
        Ok(value)
    }

    fn become_inactive(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        // Even disabled auto-power modes first verify the real AlarmManagerInternal state.
        let deep = self.lock_state().deep_state;
        let idling = self.system_services.is_alarm_idling()?;
        if (deep != DeepState::Idle && idling) || (deep == DeepState::Idle && !idling) {
            let state = match deep {
                DeepState::Active => "ACTIVE", DeepState::Inactive => "INACTIVE",
                DeepState::IdlePending => "IDLE_PENDING", DeepState::Sensing => "SENSING",
                DeepState::Locating => "LOCATING", DeepState::Idle => "IDLE",
                DeepState::IdleMaintenance => "IDLE_MAINTENANCE", DeepState::QuickDozeDelay => "QUICK_DOZE_DELAY",
            };
            let message = if idling { format!("mState={state} but AlarmManager is idling") }
                else { "mState=IDLE but AlarmManager is not idling".to_owned() };
            native_log_wtf::wtf_message(native_log_output::SYSTEM, "DeviceIdleController", &message)
                .map_err(native_handler_runtime::CallbackFailure::new)?;
        }
        let wait = self.wait_for_unlock()?;
        let state = self.lock_state();
        let screen_blocking = state.screen_on && (!wait || !state.screen_locked);
        if !state.force_idle && (state.charging || screen_blocking || self.emergency_call_active.load(Ordering::SeqCst)) {
            return Ok(());
        }
        if state.deep_enabled || state.light_enabled {
            return Err(native_handler_runtime::CallbackFailure::new(UnimplementedIdleOperation("enabled idle transition")));
        }
        Ok(())
    }

    fn become_active(&self, _: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        let state = self.lock_state();
        if state.deep_state == DeepState::Active && state.light_state == LightState::Active { return Ok(()); }
        Err(native_handler_runtime::CallbackFailure::new(UnimplementedIdleOperation("exit idle")))
    }

    fn update_interactivity(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let on = self.system_services.is_interactive()?;
        if !on {
            let inactive = {
                let mut state = self.lock_state();
                if !state.screen_on { return Ok(()); }
                state.screen_on = false;
                !state.force_idle
            };
            if inactive { self.become_inactive()?; }
        } else {
            self.lock_state().screen_on = true;
            let force = self.lock_state().force_idle;
            let locked = self.lock_state().screen_locked;
            if !force && (!locked || !self.wait_for_unlock()?) {
                self.lock_state().active_reason = 2;
                self.become_active("screen")?;
            }
        }
        Ok(())
    }

    fn update_charging(&self, charging: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        if !charging {
            let inactive = {
                let mut state = self.lock_state();
                if !state.charging { return Ok(()); }
                state.charging = false;
                !state.force_idle
            };
            if inactive { self.become_inactive()?; }
        } else {
            self.lock_state().charging = true;
            let forced = self.lock_state().force_idle;
            if !forced {
                self.lock_state().active_reason = 3;
                self.become_active("charging")?;
            }
        }
        Ok(())
    }

    fn update_quick_doze(&self, enabled: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let mut state = self.lock_state();
            state.quick_doze_activated = enabled;
            state.quick_doze_activated_while_idling = enabled
                && (state.deep_state == DeepState::Idle || state.deep_state == DeepState::IdleMaintenance);
        }
        if enabled { self.become_inactive()?; }
        Ok(())
    }

    fn on_outgoing_emergency_call(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.emergency_call_active.store(true, Ordering::SeqCst);
        let _monitor = self.monitor.enter();
        self.lock_state().active_reason = 8;
        self.become_active("emergency_call")
    }

    fn on_call_state(&self, state: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        if state == 0 && self.emergency_call_active.load(Ordering::SeqCst) {
            self.emergency_call_active.store(false, Ordering::SeqCst);
            let _monitor = self.monitor.enter();
            self.become_inactive()?;
        }
        Ok(())
    }

    fn update_connectivity(&self, broadcast: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        let manager = {
            let _monitor = self.monitor.enter();
            self.system_services.injector().connectivity_manager()?
        };
        let Some(manager) = manager else { return Ok(()); };
        // Never call ConnectivityService while holding DeviceIdle.this.
        let info = manager.get_active_network_info()?;
        let _monitor = self.monitor.enter();
        let connected = match info {
            None => false,
            Some(_) if broadcast => return Err(native_handler_runtime::CallbackFailure::new(
                UnimplementedIdleOperation("Connectivity Intent typed extras"))),
            Some(info) => info.is_connected(),
        };
        let step = {
            let mut state = self.lock_state();
            let changed = state.network_connected != connected;
            if changed { state.network_connected = connected; }
            changed && connected && state.light_state == LightState::WaitingForNetwork
        };
        if step { return Err(native_handler_runtime::CallbackFailure::new(UnimplementedIdleOperation("light network transition"))); }
        Ok(())
    }

    fn receive(&self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery, interactivity: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if interactivity {
            let _monitor = self.monitor.enter();
            return self.update_interactivity();
        }
        match delivery.intent.action.as_deref() {
            Some("android.net.conn.CONNECTIVITY_CHANGE") => self.update_connectivity(true),
            Some("android.intent.action.BATTERY_CHANGED") => {
                let charging = if delivery.owner_payload.is_empty() { false } else {
                    let extras = native_framework::native_battery_broadcast_payload::BatteryChangedExtras::decode(&delivery.owner_payload)
                        .map_err(native_handler_runtime::CallbackFailure::new)?;
                    extras.present && extras.plugged != 0
                };
                let _monitor = self.monitor.enter();
                self.update_charging(charging)
            }
            Some("android.intent.action.PACKAGE_REMOVED") => {
                if delivery.intent.extra_replacing.unwrap_or(false) || delivery.intent.data_uri.is_none() { return Ok(()); }
                // The existing shared Uri owner lacks the decoded SSP query and the original
                // removal's ExpressLog Counter. Do not implement either as a local substitute.
                Err(native_handler_runtime::CallbackFailure::new(UnimplementedIdleOperation("removed package decoded SSP/Counter")))
            }
            _ => Ok(()),
        }
    }

    fn add(
        &self,
        request: DirectTemporaryAllowlistRequest,
    ) -> Result<TemporaryAllowlistOutcome, DeviceIdleError> {
        let uid = request.uid;
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let app_id = app_id_from_uid(uid)?;
        let mut inform_network_policy = false;
        let (effective_duration_millis, end_elapsed_millis, newly_added) = {
            let _monitor = self.monitor.enter();
            let (duration, end, new_entry) = {
                let mut state = self.lock_state();
                let duration = request
                    .duration_millis
                    .min(state.max_temp_app_allowlist_duration_millis);
                let end = now.wrapping_add(duration);
                let new_entry = !state.temporary.contains_key(&app_id);
                if new_entry {
                    state.temporary.insert(
                        app_id,
                        TempEntry {
                            end_elapsed_millis: end,
                            initial_reason: request.reason.clone(),
                        },
                    );
                } else if let Some(entry) = state.temporary.get_mut(&app_id) {
                    entry.end_elapsed_millis = end;
                }
                (duration, end, new_entry)
            };
            if new_entry {
                // AOSP retains DeviceIdleController.this while allowing the effects below to
                // reenter it. None may run with the short Rust State borrow still held.
                crate::native_device_idle::errors::ignore_remote_exception(self.dependencies.battery_stats.note_temp_allowlist_start(request.reason.as_deref(), uid))?;
                self.dependencies.handler.post(
                    HandlerEvent::TempAllowlistTimeout { uid },
                    duration.max(0),
                )?;
                self.lock_state().rebuild_temp_array();
                let snapshot = self::snapshot(&self.lock_state());
                self.dependencies
                    .activity_manager
                    .update_device_idle_temp_allowlist(
                        Some(&snapshot.temporary_app_ids),
                        uid,
                        true,
                        duration,
                        request.temp_allowlist_type,
                        request.reason_code,
                        request.reason.as_deref(),
                        request.calling_uid,
                    )?;
                let snapshot = self::snapshot(&self.lock_state());
                self.dependencies
                    .power
                    .set_device_idle_temp_allowlist(&snapshot.temporary_app_ids)?;
                let snapshot = self::snapshot(&self.lock_state());
                self.dependencies
                    .app_standby
                    .set_power_save_exemption_lists(
                        &snapshot.except_idle_app_ids,
                        &snapshot.user_app_ids,
                        &snapshot.temporary_app_ids,
                    )?;
                if !request.sync {
                    self.dependencies.handler.post(
                        HandlerEvent::ReportNetworkPolicyTempAdded {
                            app_id,
                            reason_code: request.reason_code,
                            reason: request.reason.clone(),
                        },
                        0,
                    )?;
                } else {
                    inform_network_policy = true;
                }
                self.dependencies.handler.post(
                    HandlerEvent::ReportTempAllowlistChanged { uid, added: true },
                    0,
                )?;
                self.dependencies
                    .broadcasts
                    .power_save_temp_allowlist_changed()?;
            } else {
                self.dependencies
                    .activity_manager
                    .update_device_idle_temp_allowlist(
                        None,
                        uid,
                        true,
                        duration,
                        request.temp_allowlist_type,
                        request.reason_code,
                        request.reason.as_deref(),
                        request.calling_uid,
                    )?;
            }
            (duration, end, new_entry)
        };
        if inform_network_policy {
            self.dependencies
                .network_policy
                .on_temp_power_save_allowlist_change(
                    app_id,
                    true,
                    request.reason_code,
                    request.reason.as_deref(),
                )?;
        }
        Ok(TemporaryAllowlistOutcome {
            uid,
            app_id,
            effective_duration_millis,
            end_elapsed_millis,
            newly_added,
        })
    }

    fn check_timeout(&self, uid: i32) -> Result<(), DeviceIdleError> {
        let app_id = app_id_from_uid(uid)?;
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let _monitor = self.monitor.enter();
        let end = self
            .lock_state()
            .temporary
            .get(&app_id)
            .map(|entry| entry.end_elapsed_millis);
        match end {
            None => Ok(()),
            Some(end) if now >= end => self.remove(uid),
            Some(end) => self.dependencies.handler.post(
                HandlerEvent::TempAllowlistTimeout { uid },
                end.saturating_sub(now),
            ).map_err(Into::into),
        }
    }

    fn remove(&self, uid: i32) -> Result<(), DeviceIdleError> {
        let app_id = app_id_from_uid(uid)?;
        let _monitor = self.monitor.enter();
        let (entry, snapshot) = {
            let mut state = self.lock_state();
            let Some(entry) = state.temporary.remove(&app_id) else { return Ok(()); };
            state.rebuild_temp_array();
            let snapshot = snapshot(&state);
            (entry, snapshot)
        };
        self.dependencies
            .activity_manager
            .update_device_idle_temp_allowlist(
                Some(&snapshot.temporary_app_ids),
                uid,
                false,
                0,
                0,
                REASON_UNKNOWN,
                entry.initial_reason.as_deref(),
                INVALID_UID,
            )?;
        let snapshot = self::snapshot(&self.lock_state());
        self.dependencies
            .power
            .set_device_idle_temp_allowlist(&snapshot.temporary_app_ids)?;
        let snapshot = self::snapshot(&self.lock_state());
        self.dependencies
            .app_standby
            .set_power_save_exemption_lists(
                &snapshot.except_idle_app_ids,
                &snapshot.user_app_ids,
                &snapshot.temporary_app_ids,
            )?;
        self.dependencies
            .handler
            .post(HandlerEvent::ReportNetworkPolicyTempRemoved { app_id }, 0)?;
        self.dependencies.handler.post(
            HandlerEvent::ReportTempAllowlistChanged { uid, added: false },
            0,
        )?;
        self.dependencies
            .broadcasts
            .power_save_temp_allowlist_changed()?;
        crate::native_device_idle::errors::ignore_remote_exception(self.dependencies.battery_stats.note_temp_allowlist_finish(entry.initial_reason.as_deref(), app_id))?;
        Ok(())
    }

    fn require_ready(&self) -> Result<(), String> {
        if self.ready.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("DeviceIdle verification allowlist effects are not ready".to_owned())
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn snapshot(state: &State) -> AllowlistSnapshot {
    AllowlistSnapshot {
        all_app_ids: sorted_ids(
            state
                .system_all
                .values()
                .chain(state.user_all.values())
                .copied(),
        ),
        except_idle_app_ids: sorted_ids(
            state
                .system_except_idle
                .values()
                .chain(state.user_all.values())
                .copied(),
        ),
        user_app_ids: sorted_ids(state.user_all.values().copied()),
        temporary_app_ids: state.temporary.keys().copied().collect(),
    }
}

fn require_published(published: &AtomicBool) -> Result<(), String> {
    if published.load(Ordering::Acquire) {
        Ok(())
    } else {
        Err("DeviceIdle verification allowlist owner is not published".to_owned())
    }
}

#[cfg(native_services_image)]
use native_framework::{native_event_log_client, native_framework_service_manager, native_telephony_callback, native_trace_client};
