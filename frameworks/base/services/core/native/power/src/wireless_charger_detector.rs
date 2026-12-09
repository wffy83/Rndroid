// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original gravity-based wireless docking detector. Uses Power's existing Handler and
//! SystemSensorManager, retaining the 800ms asynchronous timeout and original suspend blocker.
use crate::native_power::{NativePowerEffects, suspend_blocker::{SuspendBlocker, UNKNOWN_ID}};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler, uptime_millis};
use native_monitor_client::Monitor;
use native_framework::native_system_sensor_manager::{Sensor, SensorEvent, SensorEventListener, SensorListener,
    SensorResult, SystemSensorManager};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[derive(Default)]
struct State {
    powered_wirelessly: bool, at_rest: bool, rest: [f32; 3],
    detecting: bool, detection_start: u64, must_update_rest: bool,
    total: i32, moving: i32, first: [f32; 3], last: [f32; 3],
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(|e| e.into_inner()) }
fn clear_rest(state: &mut State) { state.at_rest = false; state.rest = [0.0; 3]; }

pub struct WirelessChargerDetector {
    monitor: Monitor,
    state: Mutex<State>,
    sensors: Arc<SystemSensorManager>,
    gravity: Option<Arc<Sensor>>,
    listener: SensorListener,
    blocker: SuspendBlocker,
    timeout: TypedHandler<Arc<Self>>,
    timeout_token: CallbackToken,
}
struct Listener(Weak<WirelessChargerDetector>);
impl SensorEventListener for Listener {
    fn owner_name(&self) -> &'static str { "com.android.server.power.WirelessChargerDetector" }
    fn on_sensor_changed(&self, event: &SensorEvent<'_>) -> SensorResult<()> {
        if let Some(owner) = self.0.upgrade() {
            owner.sample([event.values[0], event.values[1], event.values[2]]);
        }
        Ok(())
    }
}
struct Timeout;
impl TypedEventDispatcher<Arc<WirelessChargerDetector>> for Timeout {
    fn dispatch(&self, owner: Arc<WirelessChargerDetector>) {
        self.try_dispatch(owner).expect("WirelessChargerDetector timeout failed");
    }
    fn try_dispatch(&self, owner: Arc<WirelessChargerDetector>) -> Result<(), CallbackFailure> {
        let _monitor = owner.monitor.enter();
        owner.finish_locked().map_err(CallbackFailure::from_boxed)
    }
}
impl WirelessChargerDetector {
    /// Called at PMS's original WirelessChargerDetector construction position, after Notifier
    /// and initial PowerGroup/listener setup. No phase-500 readiness is implied by this object.
    /// `native` must be the same PMS suspend/HAL owner; no new native authority is created.
    pub fn new(sensors: Arc<SystemSensorManager>, handler: &Handler,
        native: Arc<dyn NativePowerEffects>) -> Arc<Self> {
        let blocker = SuspendBlocker::new("PowerManagerService.WirelessChargerDetector", native);
        let timeout = handler.typed(Arc::new(Timeout));
        Arc::new_cyclic(|owner| Self { monitor: Monitor::new(), state: Mutex::new(State::default()),
            gravity: sensors.default_sensor(9), sensors,
            listener: Arc::new(Listener(owner.clone())), blocker, timeout,
            timeout_token: CallbackToken::new() })
    }
    /// Reports new wireless docking immediately; rest-position determination remains async.
    pub fn update(self: &Arc<Self>, powered: bool, plug_type: i32) -> SensorResult<bool> {
        let _monitor = self.monitor.enter();
        let previous = lock(&self.state).powered_wirelessly;
        if powered && plug_type == 4 {
            {
                let mut state = lock(&self.state);
                state.powered_wirelessly = true;
                state.must_update_rest = true;
            }
            self.start_locked()?;
        } else {
            lock(&self.state).powered_wirelessly = false;
            let at_rest = lock(&self.state).at_rest;
            if at_rest {
                if plug_type != 0 && plug_type != 4 {
                    let mut state = lock(&self.state);
                    state.must_update_rest = false;
                    clear_rest(&mut state);
                } else {
                    self.start_locked()?;
                }
            }
        }
        let state = lock(&self.state);
        Ok(state.powered_wirelessly && !previous && !state.at_rest)
    }
    fn start_locked(self: &Arc<Self>) -> SensorResult<()> {
        if lock(&self.state).detecting { return Ok(()); }
        let Some(gravity) = self.gravity.as_ref() else { return Ok(()); };
        // No Handler argument: SensorManager uses its original mMainLooper, which PMS supplied
        // as Power's Looper. The timeout remains on the original Power Handler itself.
        if !self.sensors.register_listener(Some(self.listener.clone()), Some(gravity), 50_000, None, 0)? {
            return Ok(());
        }
        self.blocker.acquire(UNKNOWN_ID)?;
        {
            let mut state = lock(&self.state);
            state.detecting = true;
            state.detection_start = uptime_millis();
            state.total = 0;
            state.moving = 0;
        }
        let options = MessageOptions { callback_token: Some(self.timeout_token), asynchronous: true,
            ..MessageOptions::default() };
        match self.timeout.send_delayed(self.clone(), 800, options) {
            // Original ignores sendMessageDelayed(false), without rolling back detection.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn finish_locked(&self) -> SensorResult<()> {
        if !lock(&self.state).detecting { return Ok(()); }
        self.sensors.unregister_listener(&self.listener, None)?;
        self.timeout.handler().remove_callbacks(self.timeout_token, None);
        let insufficient = {
            let mut state = lock(&self.state);
            let mut insufficient = None;
            if state.must_update_rest {
                clear_rest(&mut state);
                if state.total < 3 {
                    insufficient = Some(state.total);
                } else if state.moving == 0 {
                    state.at_rest = true;
                    state.rest = state.last;
                }
                state.must_update_rest = false;
            }
            insufficient
        };
        if let Some(count) = insufficient {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "WirelessChargerDetector",
                &format!("Wireless charger detector is broken.  Only received {count} samples from the gravity sensor but we need at least 3 and we expect to see about 16 on average."));
        }
        lock(&self.state).detecting = false;
        self.blocker.release(UNKNOWN_ID)?;
        Ok(())
    }
    fn sample(&self, sample: [f32; 3]) {
        let _monitor = self.monitor.enter();
        let mut state = lock(&self.state);
        if !state.detecting { return; }
        state.last = sample;
        state.total = state.total.wrapping_add(1);
        if state.total == 1 { state.first = sample; }
        else if moved(state.first, sample) { state.moving = state.moving.wrapping_add(1); }
        if state.at_rest && moved(state.rest, sample) { clear_rest(&mut state); }
    }
}
fn moved(a: [f32; 3], b: [f32; 3]) -> bool {
    // Java computes the products/sums in float BEFORE widening for double sqrt/comparison.
    let dot = ((a[0] * b[0] + a[1] * b[1]) + a[2] * b[2]) as f64;
    let length = |v: [f32; 3]| (((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]) as f64).sqrt();
    let first = length(a);
    let second = length(b);
    let min = (9.80665f32 - 1.0) as f64;
    let max = (9.80665f32 + 1.0) as f64;
    if first < min || first > max || second < min || second > max { return true; }
    dot < first * second * (5.0 * std::f64::consts::PI / 180.0).cos()
}
impl Drop for WirelessChargerDetector {
    fn drop(&mut self) {
        // Native deterministic release replaces GC/finalization, not an extra task or daemon.
        // A queued timeout retains the detector; queue disposal is the other release route.
        if let Err(error) = self.sensors.unregister_listener(&self.listener, None) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "WirelessChargerDetector",
                &format!("Sensor listener release failed: {error}"));
        }
    }
}
