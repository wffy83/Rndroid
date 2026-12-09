// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/batterysaver/BatterySaverController.java
// Copyright (C) 2017 The Android Open Source Project

//! Original BatterySaverController state changes on the shared android.bg Looper.
use crate::native_power::{battery_saver_policy::BatterySaverPolicyOwner,
    battery_saving_stats::BatterySavingStats, PowerError};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverRegistrationSpec, SendBroadcastRequest};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_battery_broadcast_payload::{BatteryChangedExtras, BatteryChangedPayloadError};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_framework::native_intent::{Intent, IntentFilter};
use native_monitor_client::Monitor;
use crate::native_power::{LowPowerModeListener, PowerManagerInternal};
use std::ffi::CString;
use std::sync::{Arc, Mutex};

const MODE_LOW_POWER: i32 = 1;
const REASON_INTERACTIVE_CHANGED: i32 = 5;

#[derive(Default)]
struct EnabledState {
    full: bool,
    adaptive: bool,
    plugged_in: bool,
    full_previous: bool,
    adaptive_previous: bool,
    interactive: bool,
}

#[derive(Clone)]
struct LowPowerListenerRegistration {
    service_type: i32,
    listener: Arc<dyn LowPowerModeListener>,
}

pub(in crate::native_power) struct BatterySaverController {
    lock: Arc<Monitor>,
    context: NativeApplicationContext,
    handler: Handler,
    policy: Arc<BatterySaverPolicyOwner>,
    stats: Arc<BatterySavingStats>,
    enabled: Mutex<EnabledState>,
    power_manager: Mutex<Option<NativeContextPowerManager>>,
    activity_thread: Mutex<Option<Arc<NativeSystemActivityThread>>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    // ArrayList order and duplicate registrations are intentional. The snapshot clones the
    // same listener objects while callbacks run without PMS.mLock.
    listeners: Mutex<Vec<LowPowerListenerRegistration>>,
    listener_package: Mutex<Option<Option<String>>>,
}

extern "C" {
    fn native_power_battery_saver_mode(full_previous: i32, adaptive_previous: i32,
        full_current: i32, adaptive_current: i32, interactive: i32,
        features: *const std::os::raw::c_char, reason: i32);
}

impl BatterySaverController {
    pub(in crate::native_power) fn new(lock: Arc<Monitor>, context: NativeApplicationContext,
        policy: Arc<BatterySaverPolicyOwner>, stats: Arc<BatterySavingStats>)
        -> Result<Arc<Self>, PowerError> {
        let background = BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        // MyHandler extends Handler(looper): synchronous and not shared, on android.bg.
        let handler = background.handler().create_handler(false, false);
        let controller = Arc::new(Self { lock, context, handler, policy, stats,
            enabled: Mutex::new(EnabledState::default()), power_manager: Mutex::new(None),
            activity_thread: Mutex::new(None), receiver: Mutex::new(None),
            listeners: Mutex::new(Vec::new()), listener_package: Mutex::new(None) });
        controller.policy.add_controller(&controller);
        native_framework::native_power_manager_client::invalidate_power_save_mode_caches()
            .map_err(|error| PowerError::Construction(
                native_framework::native_property_invalidated_cache::property_write_failure(error)))?;
        Ok(controller)
    }

    pub(in crate::native_power) fn policy(&self) -> &BatterySaverPolicyOwner { &self.policy }

    pub(in crate::native_power) fn initialize_policy(self: &Arc<Self>,
        settings: native_framework::native_content_settings_client::NativePowerSettingsClient,
        config: native_device_config_system_server::SystemServerDeviceConfig)
        -> Result<(), PowerError> {
        self.policy.system_ready(settings, config)
    }

    pub(in crate::native_power) fn policy_changed(self: &Arc<Self>) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        if self.is_full_enabled() || self.is_adaptive_enabled() {
            self.post_state_changed(true, 6)?;
        }
        Ok(())
    }

    pub(in crate::native_power) fn reset_adaptive_policy(self: &Arc<Self>, reason: i32) -> Result<bool, PowerError> {
        if !self.policy.reset_adaptive()? { return Ok(false); }
        self.post_state_changed(true, reason)?;
        Ok(true)
    }

    pub(in crate::native_power) fn add_listener(
        &self, service_type: i32, listener: Arc<dyn LowPowerModeListener>,
    ) {
        let _lock = self.lock.enter();
        self.listeners.lock().unwrap_or_else(|error| error.into_inner())
            .push(LowPowerListenerRegistration { service_type, listener });
    }

    fn get_power_manager(&self) -> Result<NativeContextPowerManager, PowerError> {
        if let Some(manager) = self.power_manager.lock()
            .unwrap_or_else(|error| error.into_inner()).as_ref() { return Ok(manager.clone()); }
        let manager = self.context.power_manager().map_err(PowerError::Context)?
            .ok_or_else(|| PowerError::NullPointer(
                "Context.getSystemService(PowerManager.class) returned null".to_owned()))?;
        *self.power_manager.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(manager.clone());
        Ok(manager)
    }

    pub(in crate::native_power) fn enable_full(self: &Arc<Self>, enabled: bool, reason: i32) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        if !self.set_full_enabled_raw(enabled)? { return Ok(()); }
        if self.update_policy_level()? { self.post_state_changed(true, reason)?; }
        Ok(())
    }
    pub(in crate::native_power) fn enable_adaptive(self: &Arc<Self>, enabled: bool, reason: i32) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        if !self.set_adaptive_enabled_raw(enabled)? { return Ok(false); }
        if !self.update_policy_level()? { return Ok(false); }
        self.post_state_changed(true, reason)?;
        Ok(true)
    }
    pub(in crate::native_power) fn set_full_policy(self: &Arc<Self>, policy: crate::native_power::BatterySaverPolicy, reason: i32) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        if !self.policy.replace_full(policy)? { return Ok(false); }
        self.post_state_changed(true, reason)?;
        Ok(true)
    }
    pub(in crate::native_power) fn set_adaptive_policy(self: &Arc<Self>, policy: crate::native_power::BatterySaverPolicy, reason: i32) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        if !self.policy.replace_adaptive(policy)? { return Ok(false); }
        self.post_state_changed(true, reason)?;
        Ok(true)
    }
    fn update_policy_level(&self) -> Result<bool, PowerError> {
        self.policy.set_level(if self.is_full_enabled() { 2 }
            else if self.is_adaptive_enabled() { 1 } else { 0 })
    }
    fn post_state_changed(self: &Arc<Self>, send_broadcast: bool, reason: i32)
        -> Result<(), PowerError> {
        match self.handler.typed(Arc::new(StateChangedDispatcher)).send(
            StateChanged { owner: self.clone(), send_broadcast, reason },
            MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }

    pub(in crate::native_power) fn system_ready(self: &Arc<Self>, activity_thread: &Arc<NativeSystemActivityThread>)
        -> Result<(), PowerError> {
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.SCREEN_ON", "android.intent.action.SCREEN_OFF",
            "android.intent.action.BATTERY_CHANGED", "android.os.action.DEVICE_IDLE_MODE_CHANGED",
            "android.os.action.LIGHT_DEVICE_IDLE_MODE_CHANGED"] { filter.add_action(action); }
        let receiver = activity_thread.broadcast_receiver(Box::new(BatterySaverReceiver {
            owner: Arc::downgrade(self),
        }));
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: "android".to_owned(), feature_id: None, receiver_id: None,
            required_permission: None, user_id: 0, flags: 0,
        }).map_err(|error| match error {
            native_framework::native_activity_thread_runtime::ContextReceiverError::Original(original) => PowerError::Construction(original),
            native_framework::native_activity_thread_runtime::ContextReceiverError::Framework(status) => PowerError::Context(status),
            native_framework::native_activity_thread_runtime::ContextReceiverError::Native(message) => PowerError::Environment(message),
        })?;
        *self.receiver.lock().unwrap_or_else(|error| error.into_inner()) = Some(receiver);
        *self.activity_thread.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(activity_thread.clone());
        // MyHandler enqueues MSG_SYSTEM_READY after registration. Its dispatch switch has no
        // case for that message, but its FIFO position on android.bg is still retained.
        match self.handler.typed(Arc::new(SystemReadyDispatcher)).send((),
            MessageOptions { what: 2, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }

    pub(in crate::native_power) fn is_enabled(&self) -> bool {
        let _lock = self.lock.enter();
        self.is_full_enabled() || (self.is_adaptive_enabled()
            && self.policy.power_save_state(0).global_battery_saver_enabled())
    }
    fn is_policy_enabled(&self) -> bool {
        let _lock = self.lock.enter();
        self.is_full_enabled() || self.is_adaptive_enabled()
    }
    pub(in crate::native_power) fn is_full_enabled(&self) -> bool {
        let _lock = self.lock.enter();
        self.enabled.lock().unwrap_or_else(|error| error.into_inner()).full
    }
    pub(in crate::native_power) fn is_adaptive_enabled(&self) -> bool {
        let _lock = self.lock.enter();
        self.enabled.lock().unwrap_or_else(|error| error.into_inner()).adaptive
    }
    fn set_full_enabled_raw(&self, value: bool) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        if self.is_full_enabled() == value { return Ok(false); }
        native_framework::native_power_manager_client::invalidate_power_save_mode_caches()
            .map_err(|error| PowerError::Construction(
                native_framework::native_property_invalidated_cache::property_write_failure(error)))?;
        self.enabled.lock().unwrap_or_else(|error| error.into_inner()).full = value;
        Ok(true)
    }
    fn set_adaptive_enabled_raw(&self, value: bool) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        if self.is_adaptive_enabled() == value { return Ok(false); }
        native_framework::native_power_manager_client::invalidate_power_save_mode_caches()
            .map_err(|error| PowerError::Construction(
                native_framework::native_property_invalidated_cache::property_write_failure(error)))?;
        self.enabled.lock().unwrap_or_else(|error| error.into_inner()).adaptive = value;
        Ok(true)
    }

    fn update_battery_saving_stats(&self) -> Result<(), PowerError> {
        let pm = self.get_power_manager()?;
        let interactive = pm.is_interactive().map_err(PowerError::Context)?;
        let doze = if pm.is_device_idle_mode().map_err(PowerError::Context)? { 2 }
            else if pm.is_light_device_idle_mode().map_err(PowerError::Context)? { 1 }
            else { 0 };
        let _lock = self.lock.enter();
        let enabled = self.enabled.lock().unwrap_or_else(|error| error.into_inner());
        self.stats.transition_state(if enabled.full { 1 } else if enabled.adaptive { 2 } else { 0 },
            i32::from(interactive), doze, i32::from(enabled.plugged_in));
        Ok(())
    }

    fn handle_state_changed(&self, send_broadcast: bool, reason: i32) -> Result<(), PowerError> {
        let interactive = self.get_power_manager()?.is_interactive().map_err(PowerError::Context)?;
        let listeners = {
            let _lock = self.lock.enter();
            let mut state = self.enabled.lock().unwrap_or_else(|error| error.into_inner());
            let features = if state.full || state.adaptive {
                self.policy.event_log_string().unwrap_or_else(|| "NULL".to_owned())
            } else { String::new() };
            let features = CString::new(features).map_err(|_| PowerError::IllegalArgument(
                "BatterySaverPolicy event log features contain NUL".to_owned()))?;
            unsafe { native_power_battery_saver_mode(i32::from(state.full_previous),
                i32::from(state.adaptive_previous), i32::from(state.full),
                i32::from(state.adaptive), i32::from(interactive), features.as_ptr(), reason); }
            state.full_previous = state.full;
            state.adaptive_previous = state.adaptive;
            let listeners = self.listeners.lock().unwrap_or_else(|error| error.into_inner()).clone();
            state.interactive = interactive;
            listeners
        };
        if let Some(pmi) = PowerManagerInternal::get() {
            pmi.set_power_mode(MODE_LOW_POWER, self.is_enabled())
                .map_err(PowerError::LocalService)?;
        }
        self.update_battery_saving_stats()?;
        if !send_broadcast { return Ok(()); }
        self.send_mode_broadcast("android.os.action.POWER_SAVE_MODE_CHANGED",
            0x4000_0000, None, None)?;
        if let Some(package) = self.get_listener_package()? {
            self.send_mode_broadcast("android.os.action.POWER_SAVE_MODE_CHANGED",
                0x1100_0000, Some(package), None)?;
        }
        self.send_mode_broadcast("android.os.action.POWER_SAVE_MODE_CHANGED_INTERNAL",
            0x4000_0000, None, Some("android.permission.DEVICE_POWER"))?;
        for listener in listeners {
            let policy = self.policy.power_save_state(listener.service_type);
            listener.listener.on_low_power_mode_changed(policy.into())
                .map_err(PowerError::LocalService)?;
        }
        Ok(())
    }

    fn get_listener_package(&self) -> Result<Option<String>, PowerError> {
        if let Some(value) = self.listener_package.lock()
            .unwrap_or_else(|error| error.into_inner()).clone() { return Ok(value); }
        let resource = self.context.system_context_string(
            crate::native_power::constructor_resources::r::CONFIG_POWERSAVEMODECHANGEDLISTENERPACKAGE)
            .map_err(PowerError::Environment)?;
        // AOSP evaluates isSystemPackage even for an empty resource string. The Package
        // owner must expose this exact query before the optional second broadcast can run.
        let _ = resource;
        Err(PowerError::NotReady("PackageManagerInternal.isSystemPackage for BatterySaverController"))
    }

    fn send_mode_broadcast(&self, action: &str, flags: u32,
        package: Option<String>, permission: Option<&str>) -> Result<(), PowerError> {
        // ContextImpl.sendBroadcastAsUser resolves the type through this Context's resolver
        // before dispatching to ActivityThread/AMS. These action-only Intents have no MIME.
        self.context.content_resolver().map_err(PowerError::Environment)?;
        let thread = self.activity_thread.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or(PowerError::NotReady("BatterySaverController ActivityThread broadcast"))?;
        let mut intent = Intent::with_action(action);
        intent.flags = flags;
        intent.package_name = package;
        thread.send_broadcast(SendBroadcastRequest {
            calling_package: self.context.package_name(), calling_feature_id: None,
            intent, owner_payload: Vec::new(), resolved_type: None,
            required_permissions: permission.map(|value| vec![value.to_owned()]).unwrap_or_default(),
            excluded_permissions: Vec::new(), excluded_packages: Vec::new(), app_op: None,
            options: Default::default(), result_to: None, initial_result: Default::default(),
            ordered: false, sticky: false, user_id: -1, broadcast_allow_list: None,
            timeout_exempt: false, share_identity: false,
        }).map(|_| ()).map_err(PowerError::Broadcast)
    }
}

struct BatterySaverReceiver { owner: std::sync::Weak<BatterySaverController> }
impl NativeBroadcastReceiver for BatterySaverReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let result = match delivery.intent.action.as_deref() {
            Some("android.intent.action.SCREEN_ON" | "android.intent.action.SCREEN_OFF") => {
                if owner.is_policy_enabled() {
                    owner.post_state_changed(false, REASON_INTERACTIVE_CHANGED)
                } else { owner.update_battery_saving_stats() }
            }
            Some("android.intent.action.BATTERY_CHANGED") => {
                let plugged = match BatteryChangedExtras::decode(&delivery.owner_payload) {
                    Ok(extras) => extras.plugged,
                    // Intent.getIntExtra(EXTRA_PLUGGED, 0) returns the caller's default
                    // when this optional extra is absent on a foreign/empty broadcast.
                    Err(BatteryChangedPayloadError::ForeignFormat) => 0,
                    Err(error) => return Err(format!(
                        "BatteryService ACTION_BATTERY_CHANGED extras: {error}").into()),
                };
                {
                    let _lock = owner.lock.enter();
                    owner.enabled.lock().unwrap_or_else(|error| error.into_inner()).plugged_in =
                        plugged != 0;
                }
                owner.update_battery_saving_stats()
            }
            Some("android.os.action.DEVICE_IDLE_MODE_CHANGED"
                | "android.os.action.LIGHT_DEVICE_IDLE_MODE_CHANGED") => {
                owner.update_battery_saving_stats()
            }
            _ => Ok(()),
        };
        // PMS/Controller code is resident in system_server. Keep the selected receiver
        // through the original failure readout, without reconstructing its Throwable.
        result.map_err(|error| error.into_callback_failure().into())
    }
}

struct StateChanged { owner: Arc<BatterySaverController>, send_broadcast: bool, reason: i32 }
struct SystemReadyDispatcher;
impl TypedEventDispatcher<()> for SystemReadyDispatcher {
    fn dispatch(&self, _: ()) {}
}
struct StateChangedDispatcher;
impl TypedEventDispatcher<StateChanged> for StateChangedDispatcher {
    fn dispatch(&self, _: StateChanged) { unreachable!("BatterySaverController uses fallible dispatch") }
    fn try_dispatch(&self, message: StateChanged) -> Result<(), CallbackFailure> {
        message.owner.handle_state_changed(message.send_broadcast, message.reason)
            .map_err(|error| error.into_callback_failure())
    }
}
