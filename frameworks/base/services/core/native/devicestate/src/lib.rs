// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DeviceStateManagerService owner: provider, ordered DisplayThread commit,
//! per-PID Binder callback registration and original SystemService publication.
//! Configured state sensors/lid and override requests still require their full owner branches;
//! they fail explicitly rather than substituting a default or acknowledging a request.
#![allow(missing_docs)]

use binder::{BinderFeatures, Interface, SpIBinder, Status, Strong};
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority,
    ActivityTaskManagerScreenObserver, TaskMovedToFrontListener};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_binder_death::{BinderDeathRecipient, DeathCallbackResult,
    is_remote_aidl_exception_status, object_identity};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextNotificationManager,
    NativeContextPackageManager};
use native_framework::native_device_state_framework::{BnDeviceStateManager,
    DeviceStateInfo, DeviceStateManager, DeviceStateManagerCallback};
use native_framework::native_local_services::{self, DuplicateService};
use crate::native_display_thread::DisplayThread;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use crate::native_system_service::SystemService;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CString};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

mod resources { include!(concat!(env!("OUT_DIR"), "/device_state_resource_ids.rs")); }
const TAG: &str = "DeviceStateManagerService";
const CANCEL_ACTION: &str = "com.android.server.devicestate.INTENT_ACTION_CANCEL_STATE";
const CONTROL_DEVICE_STATE: &str = "android.permission.CONTROL_DEVICE_STATE";
const INVALID_DEVICE_STATE: i32 = -1;

extern "C" { fn native_device_state_commit_observability(state: i32, first: bool, name: *const c_char); }

type Failure = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Failure>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn error(message: impl Into<String>) -> Failure { message.into().into() }
fn illegal_state(message: &'static str) -> Status {
    Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message))
}
fn post(handler: &Handler, callback: impl FnOnce() -> Result<()> + Send + 'static) {
    // Handler.post's false on a quitting Looper is ignored by the original service.
    let _ = HandlerExecutor::new(handler).execute_fallible(move ||
        callback().map_err(CallbackFailure::from_boxed));
}

#[derive(Clone, Eq, PartialEq)]
struct DeviceState { id: i32, name: String, flags: i32 }
impl DeviceState { fn default_state() -> Self { Self { id: 0, name: "DEFAULT".into(), flags: 0 } } }

struct ProcessRecord {
    pid: i32,
    binder_id: u64,
    callback: Strong<dyn DeviceStateManagerCallback>,
    _death: BinderDeathRecipient,
}

#[derive(Default)]
struct State {
    supported: BTreeMap<i32, DeviceState>,
    base: Option<DeviceState>,
    committed: Option<DeviceState>,
    pending: Option<DeviceState>,
    policy_waiting: bool,
    processes: BTreeMap<i32, Arc<ProcessRecord>>,
    available_for_apps: BTreeSet<i32>,
    folded: BTreeSet<i32>,
    rear_display: Option<DeviceState>,
}
impl State {
    fn info(&self) -> DeviceStateInfo {
        DeviceStateInfo { supported_states: self.supported.keys().copied().collect(),
            base_state: self.base.as_ref().map_or(INVALID_DEVICE_STATE, |value| value.id),
            current_state: self.committed.as_ref().map_or(INVALID_DEVICE_STATE, |value| value.id) }
    }
    fn update_pending(&mut self) {
        if self.pending.is_some() { return; }
        let Some(base) = self.base.as_ref() else { return; };
        if !self.supported.contains_key(&base.id) || self.committed.as_ref() == Some(base) { return; }
        self.pending = Some(base.clone());
        self.policy_waiting = true;
    }
}

pub struct DeviceStateManagerService {
    self_ref: Weak<Self>,
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    atms: Arc<ActivityTaskManagerAuthority>,
    monitor: Monitor,
    state: Mutex<State>,
    handler: Handler,
    binder: Mutex<Option<Strong<dyn DeviceStateManager>>>,
    _notification_package_manager: Mutex<Option<NativeContextPackageManager>>,
    _notification_manager: Mutex<Option<NativeContextNotificationManager>>,
    _notification_receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

struct BinderService(Weak<DeviceStateManagerService>);
impl Interface for BinderService {}
impl BinderService {
    fn owner(&self) -> binder::Result<Arc<DeviceStateManagerService>> {
        self.0.upgrade().ok_or(binder::StatusCode::DEAD_OBJECT.into())
    }
}
impl DeviceStateManager for BinderService {
    fn get_device_state_info(&self) -> binder::Result<DeviceStateInfo> {
        Ok(self.owner()?.info())
    }
    fn register_callback(&self, callback: Option<&SpIBinder>) -> binder::Result<()> {
        let callback = callback.ok_or_else(|| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("Device state callback must not be null.")))?;
        let transaction = BinderTransactionContext::capture();
        let _identity = BinderCallingIdentity::clear();
        self.owner()?.register_process(transaction.calling_pid(), callback.clone())
    }
    fn request_state(&self, _token: Option<&SpIBinder>, _state: i32, _flags: i32) -> binder::Result<()> {
        Err(illegal_state("DeviceState override request path is not connected"))
    }
    fn cancel_state_request(&self) -> binder::Result<()> {
        Err(illegal_state("DeviceState override cancellation path is not connected"))
    }
    fn request_base_state_override(&self, _token: Option<&SpIBinder>, _state: i32,
        _flags: i32) -> binder::Result<()> {
        Err(illegal_state("DeviceState base override path is not connected"))
    }
    fn cancel_base_state_override(&self) -> binder::Result<()> {
        Err(illegal_state("DeviceState base override cancellation path is not connected"))
    }
    fn on_state_request_overlay_dismissed(&self, _should_cancel: bool) -> binder::Result<()> {
        Err(illegal_state("DeviceState rear display overlay path is not connected"))
    }
}

struct CancelStateReceiver(Weak<DeviceStateManagerService>);
impl NativeBroadcastReceiver for CancelStateReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(CANCEL_ACTION) { return Ok(()); }
        let owner = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Diagnostic(
            "DeviceState notification receiver outlived owner".to_owned()))?;
        owner.on_cancel_notification().map_err(|error| ReceiverCallbackError::Diagnostic(error.to_string()))
    }
}
struct TaskObserver(Weak<DeviceStateManagerService>);
impl TaskMovedToFrontListener for TaskObserver {
    fn on_task_moved_to_front(&self) -> std::result::Result<(), String> {
        if let Some(owner) = self.0.upgrade() { owner.cancel_override_if_not_top()?; }
        Ok(())
    }
}
// The original inner ScreenObserver strongly retains its enclosing service while ATMS owns it.
struct ScreenObserver(Arc<DeviceStateManagerService>);
impl ActivityTaskManagerScreenObserver for ScreenObserver {
    fn on_awake_state_changed(&self, awake: bool) -> std::result::Result<(), CallbackFailure> {
        if !awake { self.0.cancel_override_if_not_top()
            .map_err(|error| CallbackFailure::from_boxed(error.into()))?; }
        Ok(())
    }
    fn on_keyguard_state_changed(&self, showing: bool) -> std::result::Result<(), CallbackFailure> {
        if showing { self.0.cancel_override_if_not_top()
            .map_err(|error| CallbackFailure::from_boxed(error.into()))?; }
        Ok(())
    }
}

const LOCAL_SERVICE: &str = "com.android.server.devicestate.DeviceStateManagerInternal";

impl DeviceStateManagerService {
    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("DeviceStateManagerInternal provider type"))
    }

    pub(crate) fn get_supported_state_identifiers(&self) -> Vec<i32> {
        self.info().supported_states
    }
    /// Constructor follows Provider.fromResources -> policy/provider -> DisplayThread/Handler
    /// -> provider listener callbacks -> BinderService -> ATMS lookup -> notification receiver.
    pub fn construct(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        atms: Arc<ActivityTaskManagerAuthority>) -> Result<Arc<Self>> {
        let policy_class = context.context_string_classified(
            resources::CONFIG_DEVICESPECIFICDEVICESTATEPOLICYPROVIDER)
            .map_err(|e| error(e.to_string()))?;
        if !policy_class.is_empty() {
            return Err(error(format!("Device-specific DeviceStatePolicy provider {policy_class} is not translated")));
        }
        // The original provider checks data before vendor. Do not silently map a configured
        // foldable/sensor device to the unconfigured DEFAULT state.
        for path in ["/data/system/devicestate/device_state_configuration.xml",
            "/vendor/etc/devicestate/device_state_configuration.xml"] {
            if std::path::Path::new(path).exists() {
                return Err(error(format!("DeviceStateProviderImpl configured path {path} is not translated")));
            }
        }
        // DeviceStateProviderImpl construction obtains PowerManager even without sensitive
        // flags. It installs no thermal, power-save, lid or sensor listeners for DEFAULT.
        let _power = context.power_manager().map_err(|e| error(e.to_string()))?;
        let handler = DisplayThread::process_shared().map_err(|e| error(e.to_string()))?
            .handler().create_handler(false, false);
        let owner = Arc::new_cyclic(|weak| Self {
            self_ref: weak.clone(), context, activity_thread, atms,
            monitor: Monitor::new(), state: Mutex::new(State::default()), handler,
            binder: Mutex::new(None),
            _notification_package_manager: Mutex::new(None),
            _notification_manager: Mutex::new(None),
            _notification_receiver: Mutex::new(None),
        });
        owner.update_supported_states(vec![DeviceState::default_state()])?;
        owner.set_base_state(0)?;
        let binder = BnDeviceStateManager::new_binder(BinderService(owner.self_ref.clone()),
            BinderFeatures::default());
        *lock(&owner.binder) = Some(binder);
        // Original NotificationController constructor resolves these two Context services and
        // registers its protected receiver on mHandler. Actual notification effects belong to
        // the override branch, which remains explicitly unavailable.
        *lock(&owner._notification_package_manager) = owner.context.package_manager()
            .map_err(|e| error(e.to_string()))?;
        *lock(&owner._notification_manager) = owner.context.notification_manager()
            .map_err(|e| error(e.to_string()))?;
        let mut filter = IntentFilter::default(); filter.add_action(CANCEL_ACTION);
        let (receiver, _sticky) = owner.activity_thread.register_receiver_on_handler(
            Box::new(CancelStateReceiver(owner.self_ref.clone())),
            ReceiverRegistrationSpec { filter, package_name: owner.context.package_name(),
                feature_id: None, receiver_id: None,
                required_permission: Some(CONTROL_DEVICE_STATE.to_owned()),
                user_id: owner.context.user_id() as i32, flags: 4 },
            &owner.handler).map_err(|e| error(e.to_string()))?;
        *lock(&owner._notification_receiver) = Some(receiver);
        Ok(owner)
    }

    fn update_supported_states(&self, states: Vec<DeviceState>) -> Result<()> {
        if states.is_empty() { return Err(error("Supported device states must not be empty")); }
        let _guard = self.monitor.enter();
        let old = lock(&self.state).info().supported_states;
        let mut supported = BTreeMap::new();
        for state in states { supported.insert(state.id, state); }
        let new: Vec<i32> = supported.keys().copied().collect();
        if old == new {
            lock(&self.state).supported = supported;
            return Ok(());
        }
        {
            let mut state = lock(&self.state);
            state.supported = supported;
            state.update_pending();
        }
        // Java updates the supported/pending state before setRearDisplayStateLocked's
        // resource read. Preserve that partial update if the read fails or reenters; retain
        // the original monitor, but not the additional Rust data borrow, across the call.
        let rear = self.context.context_integer(resources::CONFIG_DEVICESTATEREARDISPLAY)
            .map_err(error)?;
        {
            let mut state = lock(&self.state);
            if rear != INVALID_DEVICE_STATE { state.rear_display = state.supported.get(&rear).cloned(); }
        }
        self.notify_info_changed_async();
        self.post_policy();
        Ok(())
    }
    fn set_base_state(&self, id: i32) -> Result<()> {
        let _guard = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            let base = state.supported.get(&id).cloned().ok_or_else(|| error("Base state is not supported"))?;
            if state.base.as_ref() == Some(&base) { return Ok(()); }
            state.base = Some(base);
            state.update_pending();
        }
        self.notify_info_changed_async();
        self.post_policy();
        Ok(())
    }
    fn post_policy(&self) {
        // Original this::notifyPolicyIfNeeded retains the service until this same Handler
        // consumes or discards the Runnable; owner release is not a successful skipped call.
        let owner = self.self_ref.upgrade().expect("live DeviceState method receiver");
        post(&self.handler, move || owner.notify_policy_if_needed());
    }
    fn notify_policy_if_needed(&self) -> Result<()> {
        let state = {
            let _guard = self.monitor.enter();
            let mut state = lock(&self.state);
            if !state.policy_waiting { return Ok(()); }
            state.policy_waiting = false;
            state.pending.as_ref().ok_or_else(|| error("DeviceState policy pending state missing"))?.id
        };
        // DefaultDeviceStatePolicyImpl.configureDeviceForState invokes onComplete immediately,
        // on this same DisplayThread and outside mLock.
        self.commit_pending_state(state)
    }
    fn commit_pending_state(&self, expected: i32) -> Result<()> {
        let _guard = self.monitor.enter();
        let (new, first) = {
            let state = lock(&self.state);
            let value = state.pending.clone().ok_or_else(|| error("DeviceState commit without pending state"))?;
            if value.id != expected { return Err(error("DeviceState policy committed a different state")); }
            (value, state.committed.is_none())
        };
        let trace = format!("{}:{}", new.id, new.name);
        let c_trace = CString::new(trace.as_str()).map_err(|_| error("DeviceState name contains NUL"))?;
        unsafe { native_device_state_commit_observability(new.id, first, c_trace.as_ptr()) };
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("debug.tracing.device_state", &trace)
            .map_err(|e| error(e.to_string()))?;
        {
            let mut state = lock(&self.state);
            state.committed = Some(new);
            state.pending = None;
            state.update_pending();
        }
        self.notify_info_changed_async();
        self.post_policy();
        Ok(())
    }
    fn notify_info_changed_async(&self) {
        let _guard = self.monitor.enter();
        enum Notification {
            Pending,
            Initial,
            Ready(DeviceStateInfo, Vec<Arc<ProcessRecord>>),
        }
        let notification = {
            let state = lock(&self.state);
            if state.pending.is_some() { Notification::Pending }
            else if state.base.is_none() || state.committed.is_none() { Notification::Initial }
            else { Notification::Ready(state.info(), state.processes.values().cloned().collect()) }
        };
        match notification {
            Notification::Pending => { native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
                "Cannot notify device state info change when pending state is present."); }
            Notification::Initial => { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                "Cannot notify device state info change before the initial state has been committed."); }
            Notification::Ready(info, records) => for record in records {
                self.notify_record_async(record, info.clone());
            },
        }
    }
    fn notify_record_async(&self, record: Arc<ProcessRecord>, info: DeviceStateInfo) {
        post(&self.handler, move || {
            match record.callback.on_device_state_info_changed(Some(info)) {
                Ok(()) => (),
                Err(e) if is_remote_aidl_exception_status(&e) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Failed to notify process {} that device state changed: {e}", record.pid));
                }
                Err(e) => return Err(Box::new(e)),
            }
            Ok(())
        });
    }
    fn info(&self) -> DeviceStateInfo {
        let _guard = self.monitor.enter(); lock(&self.state).info()
    }
    fn register_process(&self, pid: i32, binder: SpIBinder) -> binder::Result<()> {
        let _guard = self.monitor.enter();
        if lock(&self.state).processes.contains_key(&pid) {
            return Err(Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some("The calling process has already registered an IDeviceStateManagerCallback.")));
        }
        let id = object_identity(&binder);
        let callback: Strong<dyn DeviceStateManagerCallback> = binder.clone().into_interface()?;
        let weak = self.self_ref.clone();
        let death = BinderDeathRecipient::new(move |_| -> DeathCallbackResult {
            if let Some(owner) = weak.upgrade() { owner.process_died(pid, id); }
            Ok(())
        });
        death.link(&binder).map_err(|e| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&e.to_string())))?;
        let record = Arc::new(ProcessRecord { pid, binder_id: id, callback, _death: death });
        lock(&self.state).processes.insert(pid, record.clone());
        let info = {
            let state = lock(&self.state);
            state.committed.as_ref().map(|_| state.info())
        };
        if let Some(info) = info { self.notify_record_async(record, info); }
        Ok(())
    }
    fn process_died(&self, pid: i32, binder_id: u64) {
        let _guard = self.monitor.enter();
        let mut state = lock(&self.state);
        if state.processes.get(&pid).map_or(false, |record| record.binder_id == binder_id) {
            state.processes.remove(&pid);
        }
        // OverrideRequestController.handleProcessDied is inert until its request branch exists.
    }
    fn on_cancel_notification(&self) -> Result<()> {
        let _guard = self.monitor.enter();
        // Original cancel runnable calls activeOverride.ifPresent; no request can be active yet.
        Ok(())
    }
    fn cancel_override_if_not_top(&self) -> std::result::Result<(), String> {
        let _guard = self.monitor.enter();
        // Original callback checks the active request flag and returns when absent.
        Ok(())
    }
    fn read_on_start_resources(&self) -> Result<()> {
        let _guard = self.monitor.enter();
        let resources = self.context.context_resources().map_err(|e| error(e.to_string()))?;
        let resources = resources.ok_or_else(
            native_framework::native_context_sdk::null_pointer_failure)?;
        let labels = resources.string_array(resources::CONFIG_DEVICESTATESAVAILABLEFORAPPREQUESTS)
            .map_err(error)?;
        let mut available = BTreeSet::new();
        for label in labels {
            let label = label.ok_or_else(|| error("DeviceState requestable resource name is null"))?;
            let id = native_framework::native_system_resources_client::system_named_identifier(&label, "integer", "android")
                .map_err(error)?;
            let state = resources.integer(id).map_err(|e| error(e.to_string()))?;
            if lock(&self.state).supported.contains_key(&state) { available.insert(state); }
            else { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Invalid device state was found in the configuration file. State id: {state}")); }
        }
        let folded = resources.int_array(resources::CONFIG_FOLDEDDEVICESTATES)
            .map_err(|e| error(e.to_string()))?;
        let mut state = lock(&self.state);
        state.available_for_apps = available;
        state.folded = folded.into_iter().collect();
        Ok(())
    }
}

impl SystemService for DeviceStateManagerService {
    fn name(&self) -> &'static str { "com.android.server.devicestate.DeviceStateManagerService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        let binder = lock(&self.binder).clone()
            .ok_or("DeviceState BinderService not constructed")?;
        native_framework::native_framework_service_manager::add_service("device_state", binder.as_binder())
            .map_err(|e| e.to_string())?;
        let owner = self.self_ref.upgrade().ok_or("DeviceState owner released before onStart")?;
        if native_local_services::add_typed_service(LOCAL_SERVICE, owner.clone()) != 0 {
            return Err(DuplicateService.to_string());
        }
        self.read_on_start_resources().map_err(|e| e.to_string())?;
        self.atms.register_task_moved_to_front_listener(Arc::new(TaskObserver(self.self_ref.clone())))
            .map_err(|e| e.to_string())?;
        self.atms.register_screen_observer(Arc::new(ScreenObserver(owner)))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
