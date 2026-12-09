// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DPC2 proximity state machine on a distinct async Handler of the Power Looper.
#![allow(missing_docs)]
use crate::display_service::{display_device_config::{DisplayDeviceConfig, Result, failure},
    wakelock_controller::{Wakelock, WakelockController}};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler, uptime_millis};
use native_monitor_client::Monitor;
use native_framework::native_sensor_manager_reference::{SensorManagerReference, SensorReference, ListenerReference, SensorChanged};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
const UNKNOWN: i32 = -1;
const NEGATIVE: i32 = 0;
const POSITIVE: i32 = 1;
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(|e| e.into_inner()) }

struct State {
    sensor: Option<SensorReference>, threshold: f32,
    pending_wait: bool, waiting: bool, ignore: bool, enabled: bool,
    pending: i32, debounce_time: i64, screen_off: bool, proximity: i32, skip_ramp: bool,
}
impl Default for State {
    fn default() -> Self { Self { sensor: None, threshold: 0.0, pending_wait: false, waiting: false,
        ignore: false, enabled: false, pending: UNKNOWN, debounce_time: -1, screen_off: false,
        proximity: UNKNOWN, skip_ramp: false } }
}
enum Event { Debounce, Ignore, Positive, Negative }
struct Message { owner: Arc<ProximityStateController>, event: Event }
struct Dispatch;
impl TypedEventDispatcher<Message> for Dispatch {
    fn dispatch(&self, message: Message) { self.try_dispatch(message).expect("DPC proximity callback failed"); }
    fn try_dispatch(&self, message: Message) -> std::result::Result<(), CallbackFailure> {
        match message.event {
            Event::Debounce => message.owner.debounce().map_err(CallbackFailure::from_boxed),
            Event::Ignore => message.owner.ignore_internal().map_err(CallbackFailure::from_boxed),
            Event::Positive => message.owner.wakelocks.on_proximity_positive(),
            Event::Negative => message.owner.wakelocks.on_proximity_negative(),
        }
    }
}
struct Listener(Weak<ProximityStateController>);
impl SensorChanged for Listener {
    fn owner_name(&self) -> &'static str { "com.android.server.display.DisplayPowerProximityStateController" }
    fn changed(&self, values: &[f32], _timestamp: i64) -> std::result::Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::from_boxed(
            failure("Unfinished Android path", "proximity callback outlived controller")))?;
        owner.sensor_changed(values).map_err(CallbackFailure::from_boxed)
    }
}
pub struct ProximityStateController {
    pending_lock: Monitor,
    state: Mutex<State>,
    display_id: i32,
    tag: String,
    config: Mutex<Arc<DisplayDeviceConfig>>,
    sensors: SensorManagerReference,
    listener: ListenerReference,
    wakelocks: Arc<WakelockController>,
    handler: TypedHandler<Message>,
    nudge: Arc<dyn Fn() -> Result<()> + Send + Sync>,
}
impl ProximityStateController {
    pub fn new(wakelocks: Arc<WakelockController>, config: Arc<DisplayDeviceConfig>,
        power_handler: &Handler, nudge: Arc<dyn Fn() -> Result<()> + Send + Sync>,
        display_id: i32, sensors: SensorManagerReference) -> Result<Arc<Self>> {
        let handler = power_handler.create_handler(true, false).typed(Arc::new(Dispatch));
        let owner = Arc::new_cyclic(|weak| Self { pending_lock: Monitor::new(),
            state: Mutex::new(State::default()), display_id,
            tag: format!("DisplayPowerProximityStateController[{display_id}]"), config: Mutex::new(config),
            listener: sensors.listener(Arc::new(Listener(weak.clone()))), sensors,
            wakelocks, handler, nudge });
        owner.load_sensor();
        Ok(owner)
    }
    fn load_sensor(&self) {
        if self.display_id != 0 { return; }
        let config = lock(&self.config).clone();
        let sensor = find_sensor(&self.sensors, config.global.proximity_sensor_type.as_deref(),
            config.global.proximity_sensor_name.as_deref(), 8);
        let mut state = lock(&self.state);
        if let Some(sensor) = sensor.as_ref() {
            // Java Math.min propagates NaN, unlike Rust f32::min.
            state.threshold = if sensor.maximum_range.is_nan() { f32::NAN } else { sensor.maximum_range.min(5.0) };
        }
        state.sensor = sensor;
    }
    pub fn notify_display_device_changed(&self, config: Arc<DisplayDeviceConfig>) {
        *lock(&self.config) = config;
        self.load_sensor();
    }
    pub fn available(&self) -> bool { lock(&self.state).sensor.is_some() }
    pub fn screen_off_because_of_proximity(&self) -> bool { lock(&self.state).screen_off }
    pub fn skip_ramp_because_of_negative(&self) -> bool { lock(&self.state).skip_ramp }
    pub fn set_pending_wait_for_negative(&self, requested: bool) -> bool {
        let _lock = self.pending_lock.enter();
        let mut state = lock(&self.state);
        if requested && !state.pending_wait { state.pending_wait = true; true } else { false }
    }
    pub fn update_pending_requests(&self) {
        let _lock = self.pending_lock.enter();
        let mut state = lock(&self.state);
        state.waiting |= state.pending_wait;
        state.pending_wait = false;
        if state.ignore { state.waiting = false; }
    }
    pub fn cleanup(&self) -> Result<()> { self.set_enabled(false) }
    pub fn update(self: &Arc<Self>, use_sensor: bool, display_state: i32) -> Result<()> {
        lock(&self.state).skip_ramp = false;
        if self.available() {
            if use_sensor && display_state != 1 {
                self.set_enabled(true)?;
                let positive = {
                    let s = lock(&self.state);
                    !s.screen_off && s.proximity == POSITIVE && !s.ignore
                };
                if positive { lock(&self.state).screen_off = true; self.notify(true)?; }
            } else {
                let waiting = {
                    let s = lock(&self.state);
                    s.waiting && s.screen_off && s.proximity == POSITIVE && display_state != 1
                };
                if waiting { self.set_enabled(true)?; }
                else { self.set_enabled(false)?; lock(&self.state).waiting = false; }
            }
            let negative = {
                let s = lock(&self.state);
                s.screen_off && (s.proximity != POSITIVE || s.ignore)
            };
            if negative { self.turn_on_after_proximity()?; }
        } else {
            self.set_enabled(false)?;
            { let mut s = lock(&self.state); s.waiting = false; s.ignore = false; }
            if lock(&self.state).screen_off { self.turn_on_after_proximity()?; }
        }
        Ok(())
    }
    fn turn_on_after_proximity(self: &Arc<Self>) -> Result<()> {
        { let mut s = lock(&self.state); s.screen_off = false; s.skip_ramp = true; }
        self.notify(false)
    }
    fn notify(self: &Arc<Self>, positive: bool) -> Result<()> {
        self.wakelocks.acquire(if positive { Wakelock::ProximityPositive } else { Wakelock::ProximityNegative })?;
        self.send(if positive { Event::Positive } else { Event::Negative },
            MessageOptions { what: 0, callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }, None)
    }
    pub fn ignore_until_changed(self: &Arc<Self>) -> Result<()> {
        self.send(Event::Ignore, MessageOptions { what: 2, ..MessageOptions::default() }, None)
    }
    fn ignore_internal(&self) -> Result<()> {
        let change = {
            let mut s = lock(&self.state);
            if !s.ignore && s.proximity == POSITIVE { s.ignore = true; true } else { false }
        };
        if change {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, &self.tag, "Ignoring proximity");
            (self.nudge)()?;
        }
        Ok(())
    }
    fn set_enabled(&self, enable: bool) -> Result<()> {
        if enable {
            let sensor = {
                let mut s = lock(&self.state);
                if s.enabled { return Ok(()); }
                s.enabled = true;
                s.ignore = false;
                s.sensor.clone()
            };
            // Original ignores false, retaining enabled=true. Register on this exact async Handler.
            self.sensors.register(&self.listener, sensor.as_ref(), 3, Some(self.handler.handler()), 0)?;
        } else {
            {
                let mut s = lock(&self.state);
                if !s.enabled { return Ok(()); }
                s.enabled = false; s.proximity = UNKNOWN; s.ignore = false; s.pending = UNKNOWN;
            }
            self.handler.handler().remove_messages(1);
            self.sensors.unregister(&self.listener)?;
            self.release_debounce()?; // must be last
        }
        Ok(())
    }
    fn release_debounce(&self) -> Result<()> {
        if self.wakelocks.release(Wakelock::ProximityDebounce)? { lock(&self.state).debounce_time = -1; }
        Ok(())
    }
    fn sensor_changed(self: &Arc<Self>, values: &[f32]) -> Result<()> {
        if !lock(&self.state).enabled { return Ok(()); }
        let time = uptime_millis() as i64;
        let distance = *values.first().ok_or_else(|| failure("ArrayIndexOutOfBoundsException", "length=0; index=0"))?;
        let positive = distance >= 0.0 && distance < lock(&self.state).threshold;
        let value = if positive { POSITIVE } else { NEGATIVE };
        { let s = lock(&self.state); if !s.enabled || s.pending == value { return Ok(()); } }
        self.handler.handler().remove_messages(1);
        {
            let mut s = lock(&self.state);
            s.pending = value;
            s.debounce_time = time.wrapping_add(if positive { 0 } else { 250 });
        }
        self.wakelocks.acquire(Wakelock::ProximityDebounce)?;
        self.debounce()
    }
    fn debounce(self: &Arc<Self>) -> Result<()> {
        let deadline = {
            let s = lock(&self.state);
            if !s.enabled || s.pending == UNKNOWN || s.debounce_time < 0 { return Ok(()); }
            s.debounce_time
        };
        if deadline <= uptime_millis() as i64 {
            let changed = {
                let mut s = lock(&self.state);
                if s.proximity != s.pending { s.ignore = false; Some(s.pending) } else { None }
            };
            if let Some(value) = changed {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, &self.tag,
                    &format!("No longer ignoring proximity [{value}]"));
            }
            { let mut s = lock(&self.state); s.proximity = s.pending; }
            (self.nudge)()?;
            self.release_debounce()?; // after the original synchronous updatePowerState call
        } else {
            self.send(Event::Debounce, MessageOptions { what: 1, ..MessageOptions::default() }, Some(deadline as u64))?;
        }
        Ok(())
    }
    fn send(self: &Arc<Self>, event: Event, options: MessageOptions, at: Option<u64>) -> Result<()> {
        let message = Message { owner: self.clone(), event };
        let result = if let Some(at) = at { self.handler.send_at_time(message, at, options) }
            else { self.handler.send(message, options) };
        match result { Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()) }
    }
}
impl Drop for ProximityStateController {
    fn drop(&mut self) {
        // Pending messages retain this owner. On final native release, do not leave its
        // listener in SensorManager. Ordinary DPC stop still calls cleanup on the Handler.
        if let Err(error) = self.cleanup() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, &self.tag, &format!("Proximity release failed: {error}"));
        }
    }
}

/// Original SensorUtils.findSensor; the two explicit empty strings disable fallback, unlike null.
pub(in crate::display_service) fn find_sensor(sensors: &SensorManagerReference, kind: Option<&str>, name: Option<&str>, fallback: i32)
    -> Option<SensorReference> {
    if name == Some("") && kind == Some("") { return None; }
    let name = name.filter(|v| !v.is_empty());
    let kind = kind.filter(|v| !v.is_empty());
    if name.is_some() || kind.is_some() {
        for sensor in sensors.all_sensors() {
            if name.map_or(true, |name| sensor.matches_name(name)) && kind.map_or(true, |kind| sensor.matches_type(kind)) {
                return Some(sensor);
            }
        }
    }
    if fallback != 0 { sensors.default_sensor(fallback) } else { None }
}
