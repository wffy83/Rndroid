// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared `DeviceStateManagerGlobal` Framework client, including callback order and cache.
use crate::native_device_state_framework::{BpDeviceStateManager, BnDeviceStateManagerCallback, DeviceStateInfo,
    DeviceStateManager, DeviceStateManagerCallback};
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use binder::binder_impl::Proxy;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

type CallbackResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;
pub trait DeviceStateCallback: Send + Sync + 'static {
    fn on_supported_states_changed(&self, _states: Vec<i32>) -> CallbackResult { Ok(()) }
    fn on_base_state_changed(&self, _state: i32) -> CallbackResult { Ok(()) }
    fn on_state_changed(&self, _state: i32) -> CallbackResult { Ok(()) }
    /// Exact original callback failure channel for SDK consumers carrying an owned Throwable.
    fn on_supported_states_changed_original(&self, states: Vec<i32>) -> Result<(), CallbackFailure> {
        self.on_supported_states_changed(states).map_err(CallbackFailure::from_boxed)
    }
    fn on_base_state_changed_original(&self, state: i32) -> Result<(), CallbackFailure> {
        self.on_base_state_changed(state).map_err(CallbackFailure::from_boxed)
    }
    fn on_state_changed_original(&self, state: i32) -> Result<(), CallbackFailure> {
        self.on_state_changed(state).map_err(CallbackFailure::from_boxed)
    }
    /// SDK references carry the original callback identity, not their fresh Frame adapter identity.
    fn sdk_identity(&self) -> Option<usize> { None }
}
/// Original Executor input at this Global's callback-wrapper field, not a new scheduler.
pub trait CallbackExecutor: Send + Sync {
    fn execute(&self, task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>) -> Result<(), CallbackFailure>;
}
struct HandlerCallbackExecutor(HandlerExecutor);
impl CallbackExecutor for HandlerCallbackExecutor {
    fn execute(&self, task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>) -> Result<(), CallbackFailure> {
        self.0.execute_fallible_original(task)
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn same_callback(a: &Arc<dyn DeviceStateCallback>, b: &Arc<dyn DeviceStateCallback>) -> bool {
    if let (Some(a), Some(b)) = (a.sdk_identity(), b.sdk_identity()) { return a == b; }
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}
struct CallbackWrapper {
    callback: Arc<dyn DeviceStateCallback>,
    executor: Arc<dyn CallbackExecutor>,
}
impl CallbackWrapper {
    fn supported(&self, states: Vec<i32>) -> Result<(), CallbackFailure> {
        let callback = self.callback.clone();
        self.executor.execute(Box::new(move || callback.on_supported_states_changed_original(states)))
    }
    fn base(&self, state: i32) -> Result<(), CallbackFailure> {
        let callback = self.callback.clone();
        self.executor.execute(Box::new(move || callback.on_base_state_changed_original(state)))
    }
    fn current(&self, state: i32) -> Result<(), CallbackFailure> {
        let callback = self.callback.clone();
        self.executor.execute(Box::new(move || callback.on_state_changed_original(state)))
    }
}
impl Clone for CallbackWrapper {
    fn clone(&self) -> Self { Self { callback: self.callback.clone(), executor: self.executor.clone() } }
}
#[derive(Default)]
struct State {
    callback_binder: Option<Strong<dyn DeviceStateManagerCallback>>,
    callbacks: Vec<CallbackWrapper>,
    last_info: Option<DeviceStateInfo>,
}
pub struct DeviceStateManagerGlobal {
    manager: Strong<dyn DeviceStateManager>,
    monitor: Monitor,
    state: Mutex<State>,
}
static INSTANCE: Mutex<Option<Arc<DeviceStateManagerGlobal>>> = Mutex::new(None);
// DeviceStateManagerGlobal.class is reentrant, unlike the short storage borrow.
static INSTANCE_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

struct GlobalCallback(Weak<DeviceStateManagerGlobal>);
impl Interface for GlobalCallback {}
impl DeviceStateManagerCallback for GlobalCallback {
    fn on_device_state_info_changed(&self, info: Option<DeviceStateInfo>) -> binder::Result<()> {
        let global = self.0.upgrade().ok_or(binder::StatusCode::DEAD_OBJECT)?;
        let info = info.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DeviceStateInfo is null")))?;
        global.handle_info(info).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn on_request_active(&self, _token: Option<SpIBinder>) -> binder::Result<()> {
        Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some("DeviceStateManagerGlobal request callbacks are not connected")))
    }
    fn on_request_canceled(&self, _token: Option<SpIBinder>) -> binder::Result<()> {
        Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some("DeviceStateManagerGlobal request callbacks are not connected")))
    }
}

impl DeviceStateManagerGlobal {
    /// Original nullable singleton lookup: absence does not freeze a null instance.
    pub fn get_instance() -> Result<Option<Arc<Self>>, CallbackFailure> {
        let _class_monitor = INSTANCE_MONITOR.enter();
        if let Some(global) = lock(&INSTANCE).as_ref() { return Ok(Some(global.clone())); }
        #[cfg(target_os = "android")]
        let service = crate::native_framework_service_manager::get_service_original("device_state")?;
        #[cfg(not(target_os = "android"))]
        let service = native_framework_service_manager_client::get_service("device_state")
            .map_err(CallbackFailure::new)?;
        let Some(binder) = service else { return Ok(None); };
        // Java Stub.asInterface returns the local interface if present. A remote Binder is
        // wrapped without NDK associateClass/descriptor preflight or extra IPC.
        let manager: Strong<dyn DeviceStateManager> = if binder.is_remote() {
            Strong::new(Box::new(BpDeviceStateManager::from_binder(binder)
                .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?))
        } else {
            binder.into_interface()
                .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?
        };
        let global = Arc::new(Self { manager, monitor: Monitor::new(), state: Mutex::new(State::default()) });
        let callback = BnDeviceStateManagerCallback::new_binder(
            GlobalCallback(Arc::downgrade(&global)), BinderFeatures::default());
        lock(&global.state).callback_binder = Some(callback.clone());
        if let Err(error) = crate::native_device_state_framework::wire::register_callback_original(&global.manager, &callback.as_binder()) {
            if error.remote_exception {
                // Only the original checked catch clears mCallback. An unchecked
                // failure retains the constructor's partial field state until drop.
                let retired = lock(&global.state).callback_binder.take();
                drop(retired);
                return Err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(
                    error.original));
            }
            return Err(error.original);
        }
        let retired = lock(&INSTANCE).replace(global.clone());
        drop(retired);
        Ok(Some(global))
    }

    pub fn get_supported_states(&self) -> binder::Result<Vec<i32>> {
        let _guard = self.monitor.enter();
        let cached = lock(&self.state).last_info.clone();
        match cached {
            Some(info) => Ok(info.supported_states),
            None => self.manager.get_device_state_info().map(|info| info.supported_states),
        }
    }

    pub fn register_callback(&self, callback: Arc<dyn DeviceStateCallback>,
        executor: HandlerExecutor) -> Result<(), String> {
        self.register_callback_with_executor(callback, Arc::new(HandlerCallbackExecutor(executor)))
            .map_err(|original| original.to_string())
    }
    /// Same original monitor/add/replay, retaining the actual supplied Executor's behavior.
    pub fn register_callback_with_executor(&self, callback: Arc<dyn DeviceStateCallback>,
        executor: Arc<dyn CallbackExecutor>) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.enter();
        let wrapper = CallbackWrapper { callback, executor };
        let info = {
            let mut state = lock(&self.state);
            if state.callbacks.iter().any(|entry| same_callback(&entry.callback, &wrapper.callback)) {
                return Ok(());
            }
            state.callbacks.push(wrapper.clone());
            state.last_info.clone()
        };
        if let Some(info) = info {
            wrapper.supported(info.supported_states)?;
            wrapper.base(info.base_state)?;
            wrapper.current(info.current_state)?;
        }
        Ok(())
    }

    pub fn unregister_callback(&self, callback: &Arc<dyn DeviceStateCallback>) {
        let _guard = self.monitor.enter();
        let retired = {
            let mut state = lock(&self.state);
            state.callbacks.iter().position(|entry| same_callback(&entry.callback, callback))
                .map(|index| state.callbacks.remove(index))
        };
        drop(retired);
    }

    /// Original same SDK-callback identity removal; no replacement callback object is constructed.
    pub fn unregister_sdk_callback(&self, identity: usize) {
        let _guard = self.monitor.enter();
        let retired = {
            let mut state = lock(&self.state);
            state.callbacks.iter().position(|entry| entry.callback.sdk_identity() == Some(identity))
                .map(|index| state.callbacks.remove(index))
        };
        drop(retired);
    }

    fn handle_info(&self, info: DeviceStateInfo) -> Result<(), CallbackFailure> {
        let (previous, callbacks) = {
            let _guard = self.monitor.enter();
            let mut state = lock(&self.state);
            let previous = state.last_info.replace(info.clone());
            (previous, state.callbacks.clone())
        };
        let diff = previous.as_ref().map_or(-1, |old| info.diff(old));
        if diff & DeviceStateInfo::CHANGED_SUPPORTED_STATES != 0 {
            for callback in &callbacks { callback.supported(info.supported_states.clone())?; }
        }
        if diff & DeviceStateInfo::CHANGED_BASE_STATE != 0 {
            for callback in &callbacks { callback.base(info.base_state)?; }
        }
        if diff & DeviceStateInfo::CHANGED_CURRENT_STATE != 0 {
            for callback in &callbacks { callback.current(info.current_state)?; }
        }
        Ok(())
    }
}
