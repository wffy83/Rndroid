// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/FaceDownDetector.java
// Copyright (C) 2021 The Android Open Source Project

//! Original FaceDownDetector: Context-cached SensorManager, conditional screen
//! receiver, MAIN callbacks and the same PMS onFlip consumer.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use crate::native_power::{NativePowerAuthority, PowerError};
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    HandlerExecutor, MessageOptions, TypedEventDispatcher, uptime_millis};
use native_framework::native_sensor_manager_reference::{ListenerReference, SensorChanged, SensorReference};
use native_framework::native_system_sensor_manager::ContextSensorManager;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "FaceDownDetector";
const NAMESPACE: &str = "attention_manager_service";
const ENABLED: &str = "enable_flip_to_screen_off";
const ACCELERATION: &str = "acceleration_threshold";
const Z_ACCELERATION: &str = "z_acceleration_threshold";
const TIME: &str = "time_threshold_millis";
const BACKOFF: &str = "face_down_interaction_backoff_millis";
// Original FaceDownReported.Response values, atoms.proto15814.
const UNKNOWN: i32 = 1;
const UNFLIP: i32 = 2;
const USER_INTERACTION: i32 = 3;
const SCREEN_OFF: i32 = 4;
extern "C" { fn native_power_face_down_stats(outcome: i32, since_flip: i64, saved: i64, until_on: i64); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Default)]
struct References {
    context: Option<NativeApplicationContext>,
    config: Option<SystemServerDeviceConfig>,
    manager: Option<ContextSensorManager>,
    accelerometer: Option<SensorReference>,
    listener: Option<ListenerReference>,
}
struct State {
    enabled: bool, latency: i32, backoff: i64,
    acceleration: f32, z_threshold: f32, z_lenient: f32, time_millis: i64,
    face_down: bool, interactive: bool, active: bool,
    last_flip: i64, previous_result: i32, previous_time: i64, millis_saved: i64,
    xy_average: f32, z_average: f32, previous_acceleration: f32, previous_acceleration_time: i64,
    z_face_down: bool, z_face_down_time: i64,
}
pub(in crate::native_power) struct FaceDownDetector {
    power: Mutex<Weak<NativePowerAuthority>>,
    handler: Handler,
    user_activity_callback: CallbackToken,
    references: Mutex<References>,
    state: Mutex<State>,
    screen_receiver: NativeBroadcastReceiverObject,
}
struct ScreenReceiver(Weak<FaceDownDetector>);
impl NativeBroadcastReceiver for ScreenReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "published Power detector source retired")))?;
        let interactive = match delivery.intent.action.as_deref() {
            Some("android.intent.action.SCREEN_OFF") => false,
            Some("android.intent.action.SCREEN_ON") => true,
            _ => return Ok(()),
        };
        lock(&owner.state).interactive = interactive;
        owner.update_active().map_err(|failure| failure.into_callback_failure().into())
    }
}
struct AccelerationListener(Weak<FaceDownDetector>);
impl SensorChanged for AccelerationListener {
    fn owner_name(&self) -> &'static str { "com.android.server.power.FaceDownDetector" }
    fn changed(&self, values: &[f32], timestamp: i64) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "registered FaceDownDetector source retired")))?;
        owner.sensor_changed(values, timestamp).map_err(|failure| failure.into_callback_failure())
    }
    fn source_root(&self) -> Result<Option<native_framework::native_application_abi::SourceLease>, CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "FaceDownDetector retired before listener publication")))?;
        Ok(Some(native_framework::native_application_abi::SourceLease::Rust(owner)))
    }
}
struct UserActivity;
impl TypedEventDispatcher<Arc<FaceDownDetector>> for UserActivity {
    fn dispatch(&self, _: Arc<FaceDownDetector>) { unreachable!("FaceDownDetector uses fallible dispatch") }
    fn try_dispatch(&self, owner: Arc<FaceDownDetector>) -> Result<(), CallbackFailure> {
        let result = if lock(&owner.state).face_down {
            let since_flip = (uptime_millis() as i64).wrapping_sub(lock(&owner.state).last_flip);
            owner.exit_face_down(USER_INTERACTION, since_flip).and_then(|()| owner.update_active())
        } else { Ok(()) };
        result.map_err(|failure| failure.into_callback_failure())
    }
}
impl FaceDownDetector {
    pub(in crate::native_power) fn new() -> Result<Arc<Self>, PowerError> {
        let handler = native_framework::native_handler_runtime::Looper::main_handler()
            .ok_or_else(|| PowerError::NullPointer("FaceDownDetector main Looper is null".into()))?
            .create_handler(false, false);
        Ok(Arc::new_cyclic(|owner| Self {
            power: Mutex::new(Weak::new()), handler, user_activity_callback: CallbackToken::new(),
            references: Mutex::new(References::default()),
            state: Mutex::new(State { enabled: false, latency: 0, backoff: 0,
                acceleration: 0.0, z_threshold: 0.0, z_lenient: 0.0, time_millis: 0,
                face_down: false, interactive: false, active: false,
                last_flip: 0, previous_result: UNKNOWN, previous_time: 0, millis_saved: 0,
                xy_average: 0.0, z_average: 0.0, previous_acceleration: 0.0,
                previous_acceleration_time: 0, z_face_down: false, z_face_down_time: 0 }),
            screen_receiver: NativeBroadcastReceiverObject::new_with_class(
                "com.android.server.power.FaceDownDetector$ScreenStateReceiver",
                Box::new(ScreenReceiver(owner.clone()))),
        }))
    }
    pub(in crate::native_power) fn bind_power(&self, power: &Arc<NativePowerAuthority>) {
        *lock(&self.power) = Arc::downgrade(power);
    }
    pub(in crate::native_power) fn system_ready(self: &Arc<Self>, context: NativeApplicationContext,
        config: SystemServerDeviceConfig, _handler: &Handler) -> Result<(), PowerError> {
        let retired = lock(&self.references).context.replace(context.clone()); drop(retired);
        let manager = ContextSensorManager::get(&context).map_err(PowerError::Context)?;
        let retired = lock(&self.references).manager.replace(manager.clone()); drop(retired);
        lock(&self.references).accelerometer = manager.default_sensor(1);
        let listener = manager.listener(Arc::new(AccelerationListener(Arc::downgrade(self))));
        let retired = lock(&self.references).listener.replace(listener); drop(retired);
        let retired = lock(&self.references).config.replace(config.clone()); drop(retired);
        self.read_values()?;
        let owner = self.clone();
        let main = context.main_thread_handler().map_err(PowerError::Context)?;
        config.register_handler_namespace_listener(NAMESPACE, HandlerExecutor::new(&main),
            Arc::new(move |properties| {
                for key in properties.properties.keys() {
                    if matches!(key.as_str(), ACCELERATION | Z_ACCELERATION | TIME | ENABLED) {
                        return owner.read_values().and_then(|()| owner.update_active())
                            .map_err(PowerError::into_callback_failure);
                    }
                    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Ignoring change on {key}"));
                }
                Ok(())
            })).map_err(PowerError::Context)?;
        self.update_active()
    }
    fn read_values(&self) -> Result<(), PowerError> {
        let (context, config) = { let references = lock(&self.references);
            (references.context.as_ref().cloned().expect("systemReady assigns Context"),
             references.config.as_ref().cloned().expect("systemReady assigns DeviceConfig")) };
        let acceleration = Self::float_flag(&config, ACCELERATION, 0.2, -2.0, 2.0)?;
        lock(&self.state).acceleration = acceleration;
        let z = Self::float_flag(&config, Z_ACCELERATION, -9.5, -15.0, 0.0)?;
        { let mut state = lock(&self.state); state.z_threshold = z; state.z_lenient = z + 1.0; }
        let time = Self::long_flag(&config, TIME, 1_000, 0, 15_000)?;
        lock(&self.state).time_millis = time;
        let latency = context.context_integer_classified(
            crate::native_power::constructor_resources::r::CONFIG_FLIPTOSCREENOFFMAXLATENCYMICROS)
            .map_err(|failure| PowerError::Construction(failure.into_callback_failure()))?;
        lock(&self.state).latency = latency;
        let backoff = Self::long_flag(&config, BACKOFF, 60_000, 0, 3_600_000)?;
        lock(&self.state).backoff = backoff;
        let old_enabled = lock(&self.state).enabled;
        let enabled = config.get_boolean(NAMESPACE, ENABLED, true).map_err(PowerError::Context)?
            && context.context_boolean_classified(crate::native_power::constructor_resources::r::CONFIG_FLIPTOSCREENOFFENABLED)
                .map_err(|failure| PowerError::Construction(failure.into_callback_failure()))?;
        lock(&self.state).enabled = enabled;
        if old_enabled != enabled {
            if !enabled {
                native_framework::native_activity_thread_runtime::platform_unregister_receiver(
                    &context, &self.screen_receiver).map_err(PowerError::Construction)?;
                lock(&self.state).interactive = false;
            } else {
                let mut filter = native_framework::native_intent::IntentFilter::default();
                filter.add_action("android.intent.action.SCREEN_OFF");
                filter.add_action("android.intent.action.SCREEN_ON");
                filter.priority = 1000; // IntentFilter.SYSTEM_HIGH_PRIORITY.
                let receiver = native_framework::native_activity_thread_runtime::platform_receiver_in_context(
                    &context, &self.screen_receiver, None).map_err(PowerError::Construction)?;
                let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
                    filter, package_name: context.package_name(),
                    feature_id: None, receiver_id: None, required_permission: None,
                    user_id: context.user_id() as i32, flags: 0,
                }).map_err(|failure| PowerError::Construction(failure.into_callback_failure()))?;
                let manager = context.power_manager().map_err(PowerError::Context)?
                    .ok_or_else(|| PowerError::NullPointer("FaceDownDetector PowerManager is null".into()))?;
                lock(&self.state).interactive = manager.is_interactive().map_err(PowerError::Context)?;
            }
        }
        let duration = if time % 1000 == 0 { format!("PT{}S", time / 1000) } else {
            let fraction = format!("{:03}", time % 1000);
            format!("PT{}.{}S", time / 1000, fraction.trim_end_matches('0'))
        };
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("readValuesFromDeviceConfig():\nmAccelerationThreshold={}\nmZAccelerationThreshold={}\nmTimeThreshold={duration}\nmIsEnabled={enabled}",
                native_float_client::to_string(acceleration), native_float_client::to_string(z)));
        Ok(())
    }
    fn float_flag(config: &SystemServerDeviceConfig, key: &str, default: f32, min: f32, max: f32)
        -> Result<f32, PowerError> {
        let value = config.get_float(NAMESPACE, key, default).map_err(PowerError::Context)?;
        if value < min || value > max {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Bad flag value supplied for: {key}"));
            Ok(default)
        } else { Ok(value) }
    }
    fn long_flag(config: &SystemServerDeviceConfig, key: &str, default: i64, min: i64, max: i64)
        -> Result<i64, PowerError> {
        let value = config.get_long(NAMESPACE, key, default).map_err(PowerError::Context)?;
        if value < min || value > max {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Bad flag value supplied for: {key}"));
            Ok(default)
        } else { Ok(value) }
    }
    fn update_active(&self) -> Result<(), PowerError> {
        let now = uptime_millis() as i64;
        let (active, should_be_active) = { let state = lock(&self.state);
            let recent = state.previous_result == USER_INTERACTION
                && now.wrapping_sub(state.previous_time) < state.backoff;
            (state.active, state.interactive && state.enabled && !recent) };
        if active == should_be_active { return Ok(()); }
        let (manager, listener, sensor, latency) = { let references = lock(&self.references);
            (references.manager.as_ref().cloned().expect("systemReady assigns SensorManager"),
             references.listener.as_ref().cloned().expect("same original sensor listener"),
             references.accelerometer.clone(), lock(&self.state).latency) };
        if should_be_active {
            let _accepted = manager.register(&listener, sensor.as_ref(), 3, None, latency)
                .map_err(PowerError::Construction)?; // Original ignores false, even for null sensor.
            if lock(&self.state).previous_result == SCREEN_OFF { self.log_screen_off(); }
        } else {
            { let mut state = lock(&self.state);
                if state.face_down && !state.interactive {
                    state.previous_result = SCREEN_OFF; state.previous_time = now;
                } }
            manager.unregister(&listener).map_err(PowerError::Construction)?;
            lock(&self.state).face_down = false;
            self.on_flip(false)?;
        }
        lock(&self.state).active = should_be_active;
        Ok(())
    }
    pub(in crate::native_power) fn user_activity(self: &Arc<Self>, event: i32) -> Result<(), PowerError> {
        if event == 5 { return Ok(()); } // USER_ACTIVITY_EVENT_FACE_DOWN.
        match self.handler.typed(Arc::new(UserActivity)).send(self.clone(), MessageOptions {
            callback_token: Some(self.user_activity_callback), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original Handler.post false ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(PowerError::Construction(failure)),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    fn sensor_changed(&self, values: &[f32], timestamp: i64) -> Result<(), PowerError> {
        let (moving, for_period, face_down) = {
            let mut state = lock(&self.state);
            if !state.active || !state.enabled { return Ok(()); }
            let xy = values[0] * values[0] + values[1] * values[1];
            state.xy_average = xy + 0.5 * (state.xy_average - xy);
            state.z_average = values[2] + 0.5 * (state.z_average - values[2]);
            if (state.xy_average - state.previous_acceleration).abs() > state.acceleration {
                state.previous_acceleration = state.xy_average;
                state.previous_acceleration_time = timestamp;
            }
            let duration = state.time_millis.wrapping_mul(1_000_000);
            let moving = timestamp.wrapping_sub(state.previous_acceleration_time) <= duration;
            let z_threshold = if state.face_down { state.z_lenient } else { state.z_threshold };
            let current = state.z_average < z_threshold;
            let for_period = current && state.z_face_down
                && timestamp.wrapping_sub(state.z_face_down_time) > duration;
            if current && !state.z_face_down { state.z_face_down_time = timestamp; state.z_face_down = true; }
            else if !current { state.z_face_down = false; }
            (moving, for_period, state.face_down)
        };
        if !moving && for_period && !face_down {
            lock(&self.state).last_flip = uptime_millis() as i64;
            lock(&self.state).face_down = true;
            self.on_flip(true)?;
        } else if !for_period && face_down {
            let since = (uptime_millis() as i64).wrapping_sub(lock(&self.state).last_flip);
            self.exit_face_down(UNFLIP, since)?;
        }
        Ok(())
    }
    fn on_flip(&self, face_down: bool) -> Result<(), PowerError> {
        let power = lock(&self.power).upgrade().expect("published PMS retains its same detector");
        power.on_flip(face_down).map_err(|failure| PowerError::Notifier(failure.into_callback_failure()))
    }
    fn exit_face_down(&self, outcome: i32, since: i64) -> Result<(), PowerError> {
        unsafe { native_power_face_down_stats(outcome, since, 0, 0); }
        { let mut state = lock(&self.state);
            state.face_down = false; state.last_flip = 0; state.previous_result = outcome;
            state.previous_time = uptime_millis() as i64; }
        self.on_flip(false)
    }
    fn log_screen_off(&self) {
        let now = uptime_millis() as i64;
        let (since, saved, until_on) = { let state = lock(&self.state);
            (state.previous_time.wrapping_sub(state.last_flip), state.millis_saved,
                now.wrapping_sub(state.previous_time)) };
        unsafe { native_power_face_down_stats(SCREEN_OFF, since, saved, until_on); }
        lock(&self.state).previous_result = UNKNOWN;
    }
    pub(in crate::native_power) fn set_millis_saved(&self, millis: i64) { lock(&self.state).millis_saved = millis; }
}
