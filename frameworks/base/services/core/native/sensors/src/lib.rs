// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SensorService constructor / LocalService object / phase-200 wait.
//! Do not invoke construction before SensorPrivacyService and the AMS UID Binder prefix are
//! published: the original C++ SensorService queries/registers with them during onFirstRef.
//! Proximity listeners use the original LocalService and mature native SensorService delegate.
//! Unselected virtual-sensor operations remain outside this entry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_monitor_client::Monitor;
use crate::native_system_service::{SystemService, SystemServerInitFuture, SystemServerInitThreadPool};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::{ffi::c_void, sync::{Arc, Weak, Mutex, MutexGuard}};

const START: &str = "StartNativeSensorService";
extern "C" {
    fn native_sensor_service_start(context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, bool),
        release: unsafe extern "C" fn(*mut c_void)) -> *mut c_void;
    fn native_sensor_service_release(handle: *mut c_void);
    fn native_sensor_service_register_proximity(handle: *mut c_void);
    fn native_sensor_service_unregister_proximity(handle: *mut c_void);
    fn native_sensor_service_trace_begin() -> i64;
    fn native_sensor_service_trace_end(start: i64);
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
struct NativeService(*mut c_void);
// The C++ container retains the original thread-safe sp<SensorService>. Access/publication of
// this retained pointer remains under SensorService's own mLock, never a new authority lock.
unsafe impl Send for NativeService {}
impl Drop for NativeService {
    fn drop(&mut self) { unsafe { native_sensor_service_release(self.0) }; }
}
struct State {
    native: Option<NativeService>,
    start: Option<Arc<SystemServerInitFuture>>,
    // Original signed-hash ArrayMap order and reference identity. The proxy retains both its
    // executor and its listener, including a snapshot already taken during removal.
    proximity: native_framework::native_array_map::ArrayMap<ListenerKey, Arc<ProximityListenerProxy>>,
}
struct Shared {
    monitor: Monitor,
    state: Mutex<State>,
}

/// Original same-services.jar proximity callback, invoked on its supplied Executor.
pub trait ProximityActiveListener: Send + Sync {
    /// Original default Object identity projection of this complete listener allocation,
    /// never its vtable, an inward field or a temporary Arc/LocalService lease wrapper.
    fn identity_hash_code(&self) -> i32 {
        let identity = self as *const Self as *const () as usize as u64;
        (identity ^ (identity >> 32)) as i32
    }
    /// Original unchecked callback failure remains on the executor's existing Looper.
    fn on_proximity_active(&self, active: bool) -> Result<(), CallbackFailure>;
}
struct ListenerKey { listener: Arc<dyn ProximityActiveListener>, hash: i32 }
impl PartialEq for ListenerKey {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.listener).cast::<()>(), Arc::as_ptr(&other.listener).cast::<()>())
    }
}
impl Eq for ListenerKey {}
impl native_framework::native_array_map::KeyHash for ListenerKey {
    fn original_hash(&self) -> i32 { self.hash }
}
struct ProximityListenerProxy {
    executor: HandlerExecutor,
    listener: Arc<dyn ProximityActiveListener>,
}
/// Retained SensorManagerInternal identity created and published by the original onStart.
pub struct SensorManagerInternal { shared: Arc<Shared> }
const LOCAL_NAME: &str = "com.android.server.sensors.SensorManagerInternal";
#[repr(C)]
struct LocalTable { acquire: unsafe fn(*mut c_void) -> Arc<SensorManagerInternal> }
unsafe fn acquire_local(context: *mut c_void) -> Arc<SensorManagerInternal> {
    let pointer = context.cast::<SensorManagerInternal>();
    Arc::increment_strong_count(pointer);
    Arc::from_raw(pointer)
}
static LOCAL_TABLE: LocalTable = LocalTable { acquire: acquire_local };
impl SensorManagerInternal {
    /// Looks up the original LocalServices record; no second registry or service is created.
    pub fn get() -> Option<Arc<Self>> {
        let service = native_framework::native_local_services::LocalService::get(LOCAL_NAME)?;
        Some(unsafe { (service.table::<LocalTable>().acquire)(service.context()) })
    }
    /// Original addProximityActiveListener: insert before first native registration, under
    /// the same SensorService mLock. A rejected duplicate does not replace its executor.
    pub fn add_proximity_active_listener(&self, executor: HandlerExecutor,
        listener: Arc<dyn ProximityActiveListener>) -> Result<(), CallbackFailure> {
        let _guard = self.shared.monitor.enter();
        let key = ListenerKey { hash: listener.identity_hash_code(), listener: listener.clone() };
        if lock(&self.shared.state).proximity.contains_key(&key) {
            return Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(
                &"listener already registered".to_utf16_vec())));
        }
        let first = {
            let mut state = lock(&self.shared.state);
            state.proximity.insert(key, Arc::new(ProximityListenerProxy { executor, listener }));
            state.proximity.len() == 1
        };
        if first {
            let pointer = lock(&self.shared.state).native.as_ref().map(|native| native.0)
                .expect("SensorService phase-200 native creation precedes this LocalService call");
            unsafe { native_sensor_service_register_proximity(pointer) };
        }
        Ok(())
    }
    /// Removes only the same listener identity; already-copied proxies retain the original
    /// in-flight callback roots. Native unregistration occurs only when the map becomes empty.
    pub fn remove_proximity_active_listener(&self, listener: &Arc<dyn ProximityActiveListener>)
        -> Result<(), CallbackFailure> {
        let _guard = self.shared.monitor.enter();
        let key = ListenerKey { hash: listener.identity_hash_code(), listener: listener.clone() };
        let removed = {
            let mut state = lock(&self.shared.state);
            state.proximity.remove(&key)
        };
        if removed.is_none() {
            return Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(
                &"listener was not registered with sensor service".to_utf16_vec())));
        }
        if lock(&self.shared.state).proximity.is_empty() {
            let pointer = lock(&self.shared.state).native.as_ref().map(|native| native.0)
                .expect("SensorService phase-200 native creation precedes this LocalService call");
            unsafe { native_sensor_service_unregister_proximity(pointer) };
        }
        drop(removed);
        Ok(())
    }
}

// ABI-INTEROP: android::NativeSensorService::ProximityActiveListenerDelegate::~ProximityActiveListenerDelegate
unsafe extern "C" fn release_proximity_context(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<Shared>>()));
}
// ABI-INTEROP: android::SensorService::ProximityActiveListener::onProximityActive
unsafe extern "C" fn proximity_changed(context: *mut c_void, active: bool) {
    // The original LocalServices/SSM roots keep the service alive. This delegate's physical
    // backreference does not turn Shared -> native delegate -> Shared into an Arc cycle.
    let Some(owner) = (*context.cast::<Weak<Shared>>()).upgrade() else { return; };
    let proxies = {
        let _guard = owner.monitor.enter();
        lock(&owner.state).proximity.values().cloned().collect::<Vec<_>>()
    };
    // Original delegate copies under mLock, then calls out only after releasing it.
    for proxy in proxies {
        let listener = proxy.listener.clone();
        if let Err(original) = proxy.executor.execute_fallible_original(move ||
            listener.on_proximity_active(active)) {
            native_framework::native_handler_runtime_owner::pend_callback_failure(
                original.into_owned_handle());
            break;
        }
    }
}

/// Rust form of the Java SystemService, not a replacement for the mature C++ sensor owner.
pub struct SensorService {
    shared: Arc<Shared>,
    local: Mutex<Option<Arc<SensorManagerInternal>>>,
}
impl SensorService {
    /// Original constructor submits the native creation task while holding mLock. The task
    /// assigns mPtr under that same lock after native construction/publication returns.
    pub fn new() -> Result<Self, crate::native_system_service::SystemServerInitThreadPoolError> {
        let shared = Arc::new(Shared { monitor: Monitor::new(), state: Mutex::new(State {
            native: None, start: None, proximity: native_framework::native_array_map::ArrayMap::new(),
        }) });
        {
            let _guard = shared.monitor.enter();
            let task_owner = shared.clone();
            let future = SystemServerInitThreadPool::submit(START, move || {
                let start = unsafe { native_sensor_service_trace_begin() };
                let callback_owner = Box::into_raw(Box::new(Arc::downgrade(&task_owner))).cast();
                let native = NativeService(unsafe { native_sensor_service_start(callback_owner,
                    proximity_changed, release_proximity_context) });
                {
                    let _guard = task_owner.monitor.enter();
                    lock(&task_owner.state).native = Some(native);
                }
                // Original traceEnd is after mPtr assignment, not a finally on task failure.
                unsafe { native_sensor_service_trace_end(start) };
                Ok(())
            })?;
            lock(&shared.state).start = Some(Arc::new(future));
        }
        Ok(Self { shared, local: Mutex::new(None) })
    }

    /// Same LocalService identity retained at onStart, for the host's actual consumers.
    /// Absence before onStart is not repaired with a second owner or an eagerly created view.
    pub fn local_service(&self) -> Option<Arc<SensorManagerInternal>> {
        lock(&self.local).clone()
    }

    /// Original phase 200 wait is OUTSIDE mLock: the init task needs mLock to publish mPtr.
    /// A failed wait leaves the original future retained; only success clears it under mLock.
    pub fn on_boot_phase(&self, phase: i32)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if phase != crate::native_system_service::PHASE_WAIT_FOR_SENSOR_SERVICE { return Ok(()); }
        let future = lock(&self.shared.state).start.clone();
        // A null Future is NOT successful readiness. SSM's strictly increasing phase gate
        // prevents a second phase 200; the full Throwable for invalid direct calls is pending.
        future.ok_or("SensorService start Future is null")?.wait(START)?;
        let _guard = self.shared.monitor.enter();
        lock(&self.shared.state).start = None;
        Ok(())
    }
}

impl SystemService for SensorService {
    fn name(&self) -> &'static str { "com.android.server.sensors.SensorService" }
    fn on_start(&self) -> Result<(), String> {
        // Native Binder publication is in the constructor task, not SystemService.onStart.
        // SSM admits a service class once. Keep this exact local identity for all consumers.
        let local = Arc::new(SensorManagerInternal { shared: self.shared.clone() });
        let result = unsafe { native_framework::native_local_services::add_service_owned(
            LOCAL_NAME, local.clone(), (&LOCAL_TABLE as *const LocalTable).cast()) };
        if result != 0 { return Err("Overriding service registration".to_owned()); }
        *lock(&self.local) = Some(local);
        Ok(())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        SensorService::on_boot_phase(self, phase).map_err(|error| error.to_string())
    }
}
