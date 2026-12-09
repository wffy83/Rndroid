// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PowerManager.java
//   Copyright (C) 2007 The Android Open Source Project

//! Context-owned Framework `PowerManager` client for the current native consumers.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(not(native_framework_libcore))]
extern crate self as native_power_manager_client;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_power_manager_interface;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use native_monitor_client::Monitor;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerExecutor,
    HandlerError, MessageOptions, TypedEventDispatcher};
use native_binder_process::BinderCallingIdentity;
use binder::unstable_api::{AIBinder, AsNative};
use native_framework_service_manager::BinderFailure;
use property_cache::{PropertyInvalidatedCache, QueryError};
use binder::{BinderFeatures, FromIBinder, Strong};
use crate::native_power_manager_interface::{PowerManagerBinder, WorkSource, WorkSourceEntry};
pub use crate::native_power_manager_interface::PowerSaveState;
use crate::native_thermal_service_interface::{BnThermalStatusListener, ThermalServiceBinder,
    ThermalStatusListener};
mod wake_lock_exception;
pub use crate::native_power_manager_interface::validate_wake_lock_parameters;

/// PowerManager.SleepData: a snapshot, not a second sleep-state owner or cache.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SleepData {
    /// Uptime of the last global transition to sleep.
    pub go_to_sleep_uptime_millis: i64,
    /// Original GO_TO_SLEEP_REASON value, without normalization.
    pub go_to_sleep_reason: i32,
}

/// Original PowerManager.sleepReasonToString, including unknown signed reason values.
pub fn sleep_reason_to_string(reason: i32) -> String {
    match reason {
        0 => "application", 1 => "device_admin", 2 => "timeout", 3 => "lid_switch",
        4 => "power_button", 5 => "hdmi", 6 => "sleep_button", 7 => "accessibility",
        8 => "force_suspend", 9 => "inattentive", 10 => "quiescent",
        11 => "display_group_removed", 12 => "display_groups_turned_off", 13 => "device_folded",
        _ => return reason.to_string(),
    }.to_owned()
}

const POWER_SAVE_CACHE: &str = "cache_key.is_power_save_mode";
const INTERACTIVE_CACHE: &str = "cache_key.is_interactive";

#[repr(C)]
struct NativePowerManager(c_void);

extern "C" {
    fn native_power_manager_create(power: *mut AIBinder, thermal: *mut AIBinder,
        manager: *mut *mut NativePowerManager) -> i32;
    fn native_power_manager_destroy(manager: *mut NativePowerManager);
    fn native_power_manager_is_interactive(manager: *mut NativePowerManager,
        interactive: *mut u8) -> i32;
    fn native_power_wake_lock_new_token() -> *mut AIBinder;
}

struct ManagerInner {
    raw: NonNull<NativePowerManager>,
    power: Strong<dyn PowerManagerBinder>,
    thermal: Strong<dyn ThermalServiceBinder>,
    handler: Handler,
    thermal_listeners: Mutex<Vec<ThermalListenerRecord>>,
    // Original PowerManager field initializers, in declaration order; cache state is shared
    // through PropertyInvalidatedCache's existing owner, not cloned into this Context.
    power_save_mode_cache: PropertyInvalidatedCache,
    interactive_cache: PropertyInvalidatedCache,
}

/// Framework PowerManager's original thermal-status listener identity.
pub trait OnThermalStatusChangedListener: Send + Sync {
    /// Runs on the Context main executor after Binder calling identity is cleared.
    fn on_thermal_status_changed(&self, status: i32) -> Result<(), CallbackFailure>;
}

struct ThermalListenerRecord {
    listener: Arc<dyn OnThermalStatusChangedListener>,
    binder: Strong<dyn ThermalStatusListener>,
}

struct ThermalListenerStub {
    listener: Arc<dyn OnThermalStatusChangedListener>,
    executor: HandlerExecutor,
}

impl binder::Interface for ThermalListenerStub {}

impl ThermalStatusListener for ThermalListenerStub {
    fn on_status_change(&self, status: i32) -> binder::Result<()> {
        let listener = Arc::clone(&self.listener);
        let _identity = BinderCallingIdentity::clear();
        self.executor.execute_fallible(move || listener.on_thermal_status_changed(status))
            .map_err(|error| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))
    }
}

/// Errors retaining the original PowerManager thermal-listener branch distinction.
#[derive(Debug)]
pub enum ThermalListenerError {
    /// Framework precondition: the identical listener was already registered.
    AlreadyRegistered,
    /// Framework precondition: no identical listener was registered.
    NotRegistered,
    /// The Thermal owner returned false from registration.
    RegistrationFailed,
    /// The Thermal owner returned false from removal.
    RemovalFailed,
    /// Original local/proxy Binder call failed.
    Binder(binder::Status),
}

impl std::fmt::Display for ThermalListenerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRegistered => write!(formatter, "Listener already registered"),
            Self::NotRegistered => write!(formatter, "Listener was not added"),
            Self::RegistrationFailed => write!(formatter, "Listener failed to set"),
            Self::RemovalFailed => write!(formatter, "Listener failed to remove"),
            Self::Binder(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ThermalListenerError {}
unsafe impl Send for ManagerInner {}
unsafe impl Sync for ManagerInner {}
impl Drop for ManagerInner {
    fn drop(&mut self) {
        unsafe { native_power_manager_destroy(self.raw.as_ptr()) };
    }
}

/// Result of the original two-stage `SystemServiceRegistry` constructor.
pub enum PowerManagerLookup {
    /// Both required services were resolved and the wrapper was constructed.
    Found(PowerManager),
    /// The named service was absent at its original lookup point.
    Missing(&'static str),
}

/// Failure distinct from an ordinary missing service.
pub enum PowerManagerFindError {
    /// The shared Framework ServiceManager lookup itself failed.
    ServiceManager(BinderFailure),
    /// The narrow platform-Binder wrapper could not retain the selected handles.
    Bridge(i32),
    /// The real Context/ActivityThread constructor has not supplied its selected H Handler.
    Context(binder::Status),
}

/// One Context-cached PowerManager retaining its selected power and thermal Binder handles.
#[derive(Clone)]
pub struct PowerManager(Arc<ManagerInner>);

impl PowerManager {
    /// Performs the original ordered power then thermal service lookup.
    pub fn find(handler: impl FnOnce() -> binder::Result<Handler>) -> Result<PowerManagerLookup, PowerManagerFindError> {
        let Some(mut power) = native_framework_service_manager::get_service("power")
            .map_err(PowerManagerFindError::ServiceManager)?
        else {
            return Ok(PowerManagerLookup::Missing("power"));
        };
        // Original IPowerManager.Stub.asInterface: a local service stays a direct call.
        let power_interface = <dyn PowerManagerBinder>::try_from(power.clone())
            .map_err(|error| PowerManagerFindError::Bridge(error as i32))?;
        let Some(mut thermal) =
            native_framework_service_manager::get_service("thermalservice")
                .map_err(PowerManagerFindError::ServiceManager)?
        else {
            return Ok(PowerManagerLookup::Missing("thermalservice"));
        };
        // Original IThermalService.Stub.asInterface runs after the thermal lookup and before
        // the ActivityThread H Handler argument is evaluated. Keep its local/proxy identity.
        let thermal_interface = <dyn ThermalServiceBinder>::try_from(thermal.clone())
            .map_err(|error| PowerManagerFindError::Bridge(error as i32))?;
        // The constructor's Handler argument is evaluated after both service lookups, before
        // instance initializers. Retain ActivityThread's H, not a new Handler on the same Looper.
        let handler = handler().map_err(PowerManagerFindError::Context)?;
        // ServiceRegistry evaluates both lookups BEFORE the PowerManager instance initializers.
        // Cache names default to property names in the original two-argument constructor.
        let power_save_mode_cache =
            PropertyInvalidatedCache::new(POWER_SAVE_CACHE, POWER_SAVE_CACHE, 1)
                .expect("literal cache property contains no NUL");
        let interactive_cache =
            PropertyInvalidatedCache::new(INTERACTIVE_CACHE, INTERACTIVE_CACHE, 1)
                .expect("literal cache property contains no NUL");
        let mut raw = std::ptr::null_mut();
        let status = unsafe {
            native_power_manager_create(
                power.as_native_mut(), thermal.as_native_mut(), &mut raw)
        };
        if status == 0 {
            let manager = NonNull::new(raw).expect("successful PowerManager construction");
            return Ok(PowerManagerLookup::Found(Self(Arc::new(ManagerInner {
                raw: manager,
                power: power_interface,
                thermal: thermal_interface,
                handler,
                thermal_listeners: Mutex::new(Vec::new()),
                power_save_mode_cache,
                interactive_cache,
            }))));
        }
        Err(PowerManagerFindError::Bridge(status))
    }

    /// Original constraint query, including local asInterface and remote rethrowFromSystemServer.
    pub fn brightness_constraint(&self, constraint: i32) -> binder::Result<f32> {
        self.0.power.get_brightness_constraint(constraint).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }

    /// Original Framework `userActivity` Binder call; Context supplies its live display id.
    pub fn user_activity(&self, display_id: i32, when: i64, event: i32, flags: i32)
        -> binder::Result<()> {
        self.0.power.user_activity(display_id, when, event, flags)
            .map_err(rethrow_service_failure)
    }

    /// Original Framework `wakeUp` call, with Context's op-package evaluated by its caller.
    pub fn wake_up(&self, when: i64, reason: i32, details: &str, package: &str)
        -> binder::Result<()> {
        self.0.power.wake_up(when, reason, Some(details.to_owned()), Some(package.to_owned()))
            .map_err(rethrow_service_failure)
    }

    /// Original Framework `goToSleep` call and remote-exception rethrow boundary.
    pub fn go_to_sleep(&self, when: i64, reason: i32, flags: i32) -> binder::Result<()> {
        self.0.power.go_to_sleep(when, reason, flags).map_err(rethrow_service_failure)
    }

    /// Original PowerManager.shutdown, using this Context's same Binder interface.
    pub fn shutdown(&self, confirm: bool, reason: Option<&str>, wait: bool) -> binder::Result<()> {
        self.0.power.shutdown(confirm, reason.map(str::to_owned), wait)
            .map_err(rethrow_service_failure)
    }

    /// Original Framework PowerManager.reboot for the admitted checkpoint-failure caller.
    /// The synchronous Binder call retains this Context's selected local/proxy interface;
    /// a successful reboot never returns because PMS waits on its posted Runnable.
    pub fn reboot(&self, reason: &str) -> binder::Result<()> {
        if reason == "userspace" {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("PowerManager userspace reboot is not implemented"),
            ));
        }
        self.0.power.reboot(false, Some(reason.to_owned()), true)
            .map_err(rethrow_service_failure)
    }

    /// Original null-key interactive query. Invalidation, corking, name disabling and cache
    /// synchronization belong to the shared PropertyInvalidatedCache owner, not this client.
    pub fn is_interactive(&self) -> Result<bool, i32> {
        let result = self.0.interactive_cache.query(&[], false, || {
            self.recompute_interactive().map(|value| Some(vec![u8::from(value)]))
        });
        match result {
            Ok(Some(value)) if value.as_slice() == [0] => Ok(false),
            Ok(Some(value)) if value.as_slice() == [1] => Ok(true),
            Err(QueryError::Recompute(error) | QueryError::Protocol(error)) => Err(error),
            // The backing Binder returns a primitive bool. Null/malformed data is an internal
            // ABI failure, never an ordinary non-interactive result.
            Ok(_) => Err(-71),
        }
    }

    /// Original null-key PropertyInvalidatedCache query, recomputed through the same local or
    /// proxy IPowerManager selected at Context construction. Binder errors are not cache misses.
    pub fn is_power_save_mode(&self) -> binder::Result<bool> {
        let result = self.0.power_save_mode_cache.query(&[], false, || {
            self.0.power.is_power_save_mode().map(|value| Some(vec![u8::from(value)]))
        });
        match result {
            Ok(Some(value)) if value.as_slice() == [0] => Ok(false),
            Ok(Some(value)) if value.as_slice() == [1] => Ok(true),
            Err(QueryError::Recompute(error)) => Err(rethrow_service_failure(error)),
            Err(QueryError::Protocol(error)) => Err(binder::Status::from(error)),
            Ok(_) => Err(binder::Status::from(-71)),
        }
    }

    /// Original PowerManager.setPowerSaveModeEnabled: one IPowerManager call, rethrowing
    /// RemoteException; the service invalidates the power-save caches.
    pub fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool> {
        self.0.power.set_power_save_mode_enabled(mode).map_err(rethrow_service_failure)
    }

    /// Original service-specific query; global power-save cache is a distinct API.
    pub fn power_save_state(&self, service_type: i32) -> binder::Result<Option<PowerSaveState>> {
        self.0.power.power_save_state(service_type).map_err(rethrow_service_failure)
    }

    /// Original uncached `PowerManager.isDeviceIdleMode` Binder query. The selected local
    /// interface retains its calling identity; a remote call rethrows only RemoteException.
    pub fn is_device_idle_mode(&self) -> binder::Result<bool> {
        self.0.power.is_device_idle_mode().map_err(rethrow_service_failure)
    }

    /// Original `isLightDeviceIdleMode` delegates through `isDeviceLightIdleMode` to Binder.
    /// The caller decides whether the light query is needed after reading deep idle.
    pub fn is_light_device_idle_mode(&self) -> binder::Result<bool> {
        self.0.power.is_light_device_idle_mode().map_err(rethrow_service_failure)
    }

    /// Original synchronous IThermalService status read, after listener registration in Blur.
    pub fn get_current_thermal_status(&self) -> binder::Result<i32> {
        self.0.thermal.current_status().map_err(rethrow_service_failure)
    }

    /// Registers a distinct listener Binder with ThermalManagerService and retains it only
    /// after the service returns true. Callback dispatch uses this manager's Context main H.
    pub fn add_thermal_status_listener(&self,
        listener: Arc<dyn OnThermalStatusChangedListener>) -> Result<(), ThermalListenerError> {
        let mut records = self.0.thermal_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if records.iter().any(|record| std::ptr::eq(
            Arc::as_ptr(&record.listener).cast::<()>(), Arc::as_ptr(&listener).cast::<()>())) {
            return Err(ThermalListenerError::AlreadyRegistered);
        }
        let callback = BnThermalStatusListener::new_binder(ThermalListenerStub {
            listener: Arc::clone(&listener),
            executor: HandlerExecutor::new(&self.0.handler),
        }, BinderFeatures::default());
        match self.0.thermal.register_status_listener(callback.as_binder())
            .map_err(|error| ThermalListenerError::Binder(rethrow_service_failure(error)))? {
            true => { records.push(ThermalListenerRecord { listener, binder: callback }); Ok(()) },
            false => Err(ThermalListenerError::RegistrationFailed),
        }
    }

    /// Unregisters the exact callback Binder, removing the map entry only on true.
    pub fn remove_thermal_status_listener(&self,
        listener: &Arc<dyn OnThermalStatusChangedListener>) -> Result<(), ThermalListenerError> {
        let mut records = self.0.thermal_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(index) = records.iter().position(|record| std::ptr::eq(
            Arc::as_ptr(&record.listener).cast::<()>(), Arc::as_ptr(listener).cast::<()>())) else {
            return Err(ThermalListenerError::NotRegistered);
        };
        let binder = records[index].binder.as_binder();
        match self.0.thermal.unregister_status_listener(binder)
            .map_err(|error| ThermalListenerError::Binder(rethrow_service_failure(error)))? {
            true => { records.remove(index); Ok(()) },
            false => Err(ThermalListenerError::RemovalFailed),
        }
    }

    fn recompute_interactive(&self) -> Result<bool, i32> {
        let mut interactive = 0;
        let status = unsafe {
            native_power_manager_is_interactive(self.0.raw.as_ptr(), &mut interactive)
        };
        if status == 0 { Ok(interactive != 0) } else { Err(status) }
    }

    /// Creates a default reference-counted partial WakeLock for the system package.
    pub fn new_partial_wake_lock(&self, tag: &str) -> Result<PowerWakeLock, i32> {
        self.new_wake_lock(1, tag, "android", -1)
    }

    /// Context supplies the validated flags and its own op-package, with the selected display.
    /// Construction allocates the token but never acquires a service wake lock.
    pub fn new_wake_lock(&self, flags: i32, tag: &str, package: &str, display: i32) -> Result<PowerWakeLock, i32> {
        // Original mReleaser identity exists before constructor assignments. The admitted
        // no-timeout API never enqueues it, but removals still use the real Handler/queue.
        let releaser = CallbackToken::new();
        let tag_hash = tag.encode_utf16().fold(0i32, |hash, unit|
            hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let token = unsafe { binder::unstable_api::new_spibinder(native_power_wake_lock_new_token()) }
            .ok_or(-12)?;
        Ok(PowerWakeLock {
            token, flags, tag: tag.to_owned(), tag_hash, releaser,
            package: package.to_owned(), display,
            _manager: self.0.clone(),
            monitor: Monitor::new(),
            state: Mutex::new(WakeLockState { internal_count: 0, external_count: 0,
                reference_counted: true, held: false, work_source: None, history_tag: None }),
        })
    }
}

/// Original PowerManager.invalidateIsInteractiveCaches, used by the Power authority under its
/// original lock before publishing a changed wakefulness, and at the end of construction.
pub fn invalidate_is_interactive_caches() -> Result<(), property_cache::PropertyWriteError> {
    property_cache::invalidate(
        std::ffi::CStr::from_bytes_with_nul(b"cache_key.is_interactive\0").unwrap())
}

/// Original PowerManager.invalidatePowerSaveModeCaches. BatterySaverController is its producer;
/// it does not share a nonce or enabled state with the interactive query.
pub fn invalidate_power_save_mode_caches() -> Result<(), property_cache::PropertyWriteError> {
    property_cache::invalidate(
        std::ffi::CStr::from_bytes_with_nul(b"cache_key.is_power_save_mode\0").unwrap())
}

/// Default reference-counted WakeLock created by a Context's PowerManager.
/// The state machine uses the original typed IPowerManager, including local
/// asInterface calls and original Handler/trace/final-release ordering. Unselected public
/// WakeLock operations remain outside this recovery path.
pub struct PowerWakeLock {
    token: binder::SpIBinder,
    flags: i32,
    tag: String,
    tag_hash: i32,
    releaser: CallbackToken,
    package: String,
    display: i32,
    // PowerManager.WakeLock retains the manager and therefore both constructor Binder handles.
    _manager: Arc<ManagerInner>,
    monitor: Monitor,
    state: Mutex<WakeLockState>,
}
struct WakeLockState {
    internal_count: i32,
    external_count: i32,
    reference_counted: bool,
    held: bool,
    // Original copy/set semantics: no mutable alias to the caller's WorkSource.
    work_source: Option<WorkSource>,
    history_tag: Option<String>,
}

fn rethrow_service_failure(error: binder::Status) -> binder::Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error }
}

fn single_uid_source(uid: Option<i32>) -> Option<WorkSource> {
    uid.map(|uid| WorkSource { entries: vec![WorkSourceEntry {
        // Preserve the signed Java int's bits in the existing owner protocol representation.
        uid: uid as u32, package_name: None,
    }], chains: Vec::new() })
}

impl PowerWakeLock {
    /// Original synchronized(mToken) assignment; counts/held are deliberately not reset.
    pub fn set_reference_counted(&self, value: bool) {
        let _monitor = self.monitor.enter();
        self.state.lock().expect("WakeLock fields").reference_counted = value;
    }

    /// Reads the original held field under the same token monitor.
    pub fn is_held(&self) -> bool {
        let _monitor = self.monitor.enter();
        self.state.lock().expect("WakeLock fields").held
    }

    /// Existing single-UID consumers use the same original setWorkSource implementation.
    pub fn set_work_source_uid(&self, uid: Option<i32>) -> binder::Result<()> {
        self.set_work_source(single_uid_source(uid).as_ref())
    }

    /// Original unsynchronized field assignment; no token monitor or service update.
    pub fn set_history_tag(&self, tag: Option<&str>) {
        self.state.lock().expect("WakeLock fields").history_tag = tag.map(str::to_owned);
    }

    /// Copy changed attribution before updating a held service lock; failure retains the copy.
    pub fn set_work_source(&self, source: Option<&WorkSource>) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let source = source.filter(|source| !source.is_empty());
        let update = {
            let mut state = self.state.lock().expect("WakeLock fields");
            let changed = match (&state.work_source, source) {
                (None, None) => false,
                (Some(old), Some(new)) => !old.android_equals(new),
                _ => true,
            };
            if changed { state.work_source = source.cloned(); }
            changed && state.held
        };
        if !update { return Ok(()); }
        let (source, history) = {
            let state = self.state.lock().expect("WakeLock fields");
            (state.work_source.clone(), state.history_tag.clone())
        };
        self._manager.power.update_wake_lock_work_source(
            self.token.clone(), source, history).map_err(rethrow_service_failure)
    }

    /// Acquires without a timeout; failed service calls retain the already-incremented counts.
    pub fn acquire(&self) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let acquire = {
            let mut state = self.state.lock().expect("WakeLock fields");
            state.internal_count = state.internal_count.wrapping_add(1);
            state.external_count = state.external_count.wrapping_add(1);
            !state.reference_counted || state.internal_count == 1
        };
        if !acquire { return Ok(()); }
        self._manager.handler.remove_callbacks(self.releaser, None);
        native_trace_client::async_trace_for_track_begin(native_trace_client::TAG_POWER,
            Some("WakeLocks"), Some(&self.tag), self.tag_hash);
        // No non-reentrant Rust guard crosses the original service call or its reentry.
        let (source, history) = {
            let state = self.state.lock().expect("WakeLock fields");
            (state.work_source.clone(), state.history_tag.clone())
        };
        self._manager.power.acquire_wake_lock(self.token.clone(), self.flags as u32,
            self.tag.clone(), self.package.clone(), source, history,
            self.display, None).map_err(rethrow_service_failure)?;
        self.state.lock().expect("WakeLock fields").held = true;
        Ok(())
    }

    /// Original acquire(long): acquire under the same token monitor, then post the
    /// same releaser on the manager's existing Handler. A queued source separately
    /// retains this whole WakeLock through dispatch, cancellation and recycle.
    pub fn acquire_with_timeout(self: &Arc<Self>, timeout: i64) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        self.acquire()?;
        // Pending owns the dispatcher independently of event.take(). Its original
        // releaser/source therefore remains rooted until Message.recycle/discard,
        // rather than only until release(flags) returns.
        let handler = self._manager.handler.clone().typed(Arc::new(
            WakeLockTimeoutDispatcher { source: self.clone() }));
        match handler.send_delayed((),
            timeout.max(0) as u64, MessageOptions {
                callback_token: Some(self.releaser), ..MessageOptions::default()
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(
                native_binder_death::failure::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error))),
        }
    }

    /// Releases one external reference to this WakeLock.
    pub fn release(&self) -> binder::Result<()> {
        self.release_flags(0)
    }

    fn release_flags(&self, flags: i32) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let remove_releaser = {
            let mut state = self.state.lock().expect("WakeLock fields");
            if state.internal_count > 0 { state.internal_count -= 1; }
            if flags & (1 << 16) == 0 {
                state.external_count = state.external_count.wrapping_sub(1);
            }
            !state.reference_counted || state.internal_count == 0
        };
        if remove_releaser {
            self._manager.handler.remove_callbacks(self.releaser, None);
            // Removal may release queued payloads; read held afterwards, without holding a
            // non-reentrant data lock over Handler, Trace or Binder operations.
            let held = self.state.lock().expect("WakeLock fields").held;
            if held {
                native_trace_client::async_trace_for_track_end(native_trace_client::TAG_POWER,
                    Some("WakeLocks"), self.tag_hash);
                self._manager.power.release_wake_lock(self.token.clone(), flags as u32)
                    .map_err(rethrow_service_failure)?;
                self.state.lock().expect("WakeLock fields").held = false;
            }
        }
        let under_locked = {
            let state = self.state.lock().expect("WakeLock fields");
            state.reference_counted && state.external_count < 0
        };
        if under_locked { Err(wake_lock_exception::under_locked(&self.tag)) } else { Ok(()) }
    }
}

struct WakeLockTimeoutDispatcher { source: Arc<PowerWakeLock> }
impl TypedEventDispatcher<()> for WakeLockTimeoutDispatcher {
    fn dispatch(&self, event: ()) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, _event: ()) -> Result<(), CallbackFailure> {
        self.source.release_flags(1 << 16)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
}

impl Drop for PowerWakeLock {
    fn drop(&mut self) {
        let finalized = (|| {
            let _monitor = self.monitor.enter();
            if self.state.lock().expect("WakeLock fields").held {
                crate::native_log_wtf::wtf_message(crate::native_log_wtf::MAIN, "PowerManager",
                    &format!("WakeLock finalized while still held: {}", self.tag))
                    .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                native_trace_client::async_trace_for_track_end(native_trace_client::TAG_POWER,
                    Some("WakeLocks"), self.tag_hash);
                self._manager.power.release_wake_lock(self.token.clone(), 0)
                    .map_err(rethrow_service_failure)
                    .map_err(native_binder_death::failure::status_to_callback_failure)?;
            }
            Ok::<(), CallbackFailure>(())
        })();
        // Original Daemons.doFinalize catches the escaping Throwable after the token
        // monitor unwinds, logs that SAME cause and then retires the original object.
        // No finalizer daemon/thread is added; finalization never changes reference counts.
        if let Err(original) = finalized {
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&original) {
                let _ = unsafe { native_system::log_error_with_exception(
                    &"Uncaught exception thrown by finalizer".to_utf16_vec(), readout) };
            } else {
                native_system::log_error_record(
                    &"Native WakeLock finalizer error has no original Throwable readout"
                        .to_utf16_vec());
            }
        }
    }
}
