// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CameraServiceProxy's normal Android-14 constructor, Binder and user-notification path.
//! Camera-use policy and phase-1000 consumers remain explicit incomplete branches.
#![allow(missing_docs)]

use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedHandler, THREAD_PRIORITY_DISPLAY};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use crate::native_service_thread::ServiceThread;
use crate::native_system_service::{SystemService, TargetUser, PHASE_BOOT_COMPLETED};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

mod resources { include!(concat!(env!("OUT_DIR"), "/camera_proxy_resource_ids.rs")); }
const TAG: &str = "CameraService_proxy";
const MSG_SWITCH_USER: i32 = 1;
const MSG_NOTIFY_DEVICE_STATE: i32 = 2;
const RETRY_TIMES: i32 = 60;
const RETRY_DELAY_MS: u64 = 20;
const ACTIONS: [&str; 7] = [
    "android.intent.action.USER_ADDED", "android.intent.action.USER_REMOVED",
    "android.intent.action.USER_INFO_CHANGED", "android.intent.action.MANAGED_PROFILE_ADDED",
    "android.intent.action.MANAGED_PROFILE_REMOVED",
    "android.hardware.usb.action.USB_DEVICE_ATTACHED",
    "android.hardware.usb.action.USB_DEVICE_DETACHED",
];
const LOCAL_KEY: &str = "com.android.server.camera.CameraServiceProxy";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn error(message: impl Into<String>) -> String { message.into() }

#[repr(C)]
struct BinderCallbacks {
    release: unsafe extern "C" fn(*mut c_void),
    ping: unsafe extern "C" fn(*mut c_void) -> i32,
    camera_died: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct LocalTable { dump_usage_events: unsafe extern "C" fn(*mut c_void) -> i32 }
extern "C" {
    fn native_camera_proxy_publish(owner: *mut c_void, callbacks: BinderCallbacks) -> i32;
    fn native_camera_proxy_notify_users(ids: *const i32, length: usize) -> i32;
    fn native_camera_proxy_notify_device_state(state: i64) -> i32;
}

enum Event { Switch(i32), DeviceState(i32) }
#[derive(Default)]
struct State {
    enabled_users: Option<BTreeSet<i32>>,
    last_user: i32,
    device_state: i64,
    last_reported_device_state: i64,
}

pub struct CameraServiceProxy {
    self_ref: Weak<Self>,
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    _service_thread: ServiceThread,
    _handler: Handler,
    events: TypedHandler<Event>,
    monitor: Monitor,
    state: Mutex<State>,
    user_manager: Mutex<Option<NativeContextUserManager>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    _notify_nfc: bool,
    _folded_states: Vec<i32>,
}

struct Receiver(Weak<CameraServiceProxy>);
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(action) = delivery.intent.action.as_deref() else { return Ok(()); };
        let owner = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Diagnostic(
            "CameraServiceProxy receiver outlived its owner".into()))?;
        if ACTIONS[..5].contains(&action) {
            owner.user_topology_changed().map_err(ReceiverCallbackError::Diagnostic)
        } else if ACTIONS[5..].contains(&action) {
            // The Parcelable USB-device route must be paired with UsbManager before delivery.
            Err(ReceiverCallbackError::Diagnostic(
                "CameraServiceProxy USB camera hotplug path is not connected".into()))
        } else { Ok(()) }
    }
}

unsafe extern "C" fn release_binder_owner(owner: *mut c_void) {
    drop(Arc::from_raw(owner.cast::<CameraServiceProxy>()));
}
unsafe extern "C" fn ping(owner: *mut c_void) -> i32 {
    let owner = &*owner.cast::<CameraServiceProxy>();
    owner.notify_switch_with_retries(RETRY_TIMES);
    owner.notify_device_state_with_retries(RETRY_TIMES);
    0
}
unsafe extern "C" fn camera_died(owner: *mut c_void) {
    let _owner = &*owner.cast::<CameraServiceProxy>();
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG, "Native camera service has died");
    // No session can enter the active map until notifyCameraState is attached. Its later
    // batch must pair the map clear and conditional NFC restoration with this death edge.
}
unsafe extern "C" fn release_local(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<Arc<CameraServiceProxy>>()));
}
unsafe extern "C" fn dump_usage_events(_owner: *mut c_void) -> i32 { -38 }
static LOCAL_TABLE: LocalTable = LocalTable { dump_usage_events };

impl CameraServiceProxy {
    pub fn construct(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>) -> Result<Arc<Self>, String> {
        let thread = ServiceThread::start(TAG, THREAD_PRIORITY_DISPLAY, false)
            .map_err(|e| error(e.to_string()))?;
        let handler = thread.create_handler(false);
        let notify_nfc = native_framework::native_system_properties::get_int("ro.camera.notify_nfc", 0)
            .map_err(|e| error(e.to_string()))? > 0;
        let folded_states = context.context_int_array(resources::CONFIG_FOLDEDDEVICESTATES)
            .map_err(|e| error(e.to_string()))?;
        let owner = Arc::new_cyclic(|weak: &Weak<Self>| {
            let event_owner = weak.clone();
            let events = handler.typed(Arc::new(move |event| {
                if let Some(owner) = event_owner.upgrade() {
                    match event {
                        Event::Switch(retries) => owner.notify_switch_with_retries(retries),
                        Event::DeviceState(retries) => owner.notify_device_state_with_retries(retries),
                    }
                }
            }));
            Self { self_ref: weak.clone(), context, activity_thread,
                _service_thread: thread, _handler: handler, events, monitor: Monitor::new(),
                state: Mutex::new(State::default()), user_manager: Mutex::new(None),
                receiver: Mutex::new(None), _notify_nfc: notify_nfc,
                _folded_states: folded_states }
        });
        Ok(owner)
    }

    fn enabled_profiles(&self, user: i32) -> Result<BTreeSet<i32>, String> {
        let manager = lock(&self.user_manager);
        manager.as_ref().ok_or_else(|| error("UserManagerService must start before CameraServiceProxy"))?
            .enabled_profile_ids(user).map(|ids| ids.into_iter().collect())
            .map_err(|e| error(e.to_string()))
    }
    fn switch_user(&self, user: i32) -> Result<(), String> {
        let _guard = self.monitor.enter();
        let enabled = self.enabled_profiles(user)?;
        let changed = {
            let mut state = lock(&self.state);
            state.last_user = user;
            if state.enabled_users.as_ref() == Some(&enabled) { false }
            else { state.enabled_users = Some(enabled); true }
        };
        if changed { self.notify_switch_with_retries_locked(RETRY_TIMES); }
        Ok(())
    }
    fn user_topology_changed(&self) -> Result<(), String> {
        let _guard = self.monitor.enter();
        if lock(&self.state).enabled_users.is_none() { return Ok(()); }
        let user = lock(&self.state).last_user;
        self.switch_user(user)
    }
    fn notify_switch_with_retries(&self, retries: i32) {
        let _guard = self.monitor.enter();
        self.notify_switch_with_retries_locked(retries);
    }
    fn notify_switch_with_retries_locked(&self, retries: i32) {
        let ids = match lock(&self.state).enabled_users.as_ref() {
            Some(users) => users.iter().copied().collect::<Vec<_>>(), None => return,
        };
        let result = unsafe { native_camera_proxy_notify_users(ids.as_ptr(), ids.len()) };
        if result == 0 || retries <= 0 { return; }
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
            "Could not notify cameraserver, camera service not available or remote failure.");
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
            "Could not notify camera service of user switch, retrying...");
        let _ = self.events.send_delayed(Event::Switch(retries - 1), RETRY_DELAY_MS,
            MessageOptions { what: MSG_SWITCH_USER, ..MessageOptions::default() });
    }
    fn notify_device_state_with_retries(&self, retries: i32) {
        let _guard = self.monitor.enter();
        let state = lock(&self.state).device_state;
        let result = unsafe { native_camera_proxy_notify_device_state(state) };
        if result == 0 { lock(&self.state).last_reported_device_state = state; return; }
        if retries <= 0 { return; }
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
            "Could not notify cameraserver, camera service not available or remote failure.");
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
            "Could not notify camera service of device state change, retrying...");
        let _ = self.events.send_delayed(Event::DeviceState(retries - 1), RETRY_DELAY_MS,
            MessageOptions { what: MSG_NOTIFY_DEVICE_STATE, ..MessageOptions::default() });
    }
}

impl SystemService for CameraServiceProxy {
    fn name(&self) -> &'static str { "com.android.server.camera.CameraServiceProxy" }
    fn on_start(&self) -> Result<(), String> {
        let manager = self.context.user_manager().map_err(|e| e.to_string())?
            .ok_or("UserManagerService must start before CameraServiceProxy")?;
        *lock(&self.user_manager) = Some(manager);
        let mut filter = IntentFilter::default();
        for action in ACTIONS { filter.add_action(action); }
        let (receiver, _) = self.activity_thread.register_receiver(
            Some(Box::new(Receiver(self.self_ref.clone()))),
            ReceiverRegistrationSpec { filter, package_name: self.context.package_name(),
                feature_id: None, receiver_id: None, required_permission: None,
                user_id: self.context.user_id() as i32, flags: 0 })
            .map_err(|e| e.to_string())?;
        *lock(&self.receiver) = receiver;
        let owner = self.self_ref.upgrade().ok_or("CameraServiceProxy owner released")?;
        let retained = Arc::into_raw(owner.clone()).cast_mut().cast::<c_void>();
        let result = unsafe { native_camera_proxy_publish(retained, BinderCallbacks {
            release: release_binder_owner, ping, camera_died }) };
        if result != 0 { return Err(format!("Camera Binder publication failed: {result}")); }
        let context = Box::into_raw(Box::new(owner)).cast::<c_void>();
        unsafe { native_framework::native_local_services::add_service(LOCAL_KEY, context,
            (&LOCAL_TABLE as *const LocalTable).cast(), release_local) }
            .map_err(|e| e.to_string())
    }
    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        let _guard = self.monitor.enter();
        if lock(&self.state).enabled_users.is_none() { self.switch_user(user.user_id() as i32)?; }
        Ok(())
    }
    fn on_user_switching(&self, _from: Option<&TargetUser>, to: &TargetUser) -> Result<(), String> {
        self.switch_user(to.user_id() as i32)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_BOOT_COMPLETED {
            return Err("Camera phase-1000 JobScheduler/WMS/DeviceState consumers are not connected".into());
        }
        Ok(())
    }
}
