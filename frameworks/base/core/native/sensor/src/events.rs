// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemSensorManager's continuous listener map and Base/SensorEventQueue state.
//! The native Receiver has a weak backedge; a poll batch retains both queue and manager.
use super::{Sensor, SystemSensorManager};
use native_handler_runtime::{CallbackFailure, Handler, MessageQueue};
use std::{collections::BTreeMap, ffi::{c_char, c_void, CString}, ptr::NonNull,
    sync::{Arc, Mutex, MutexGuard, Weak}};

pub type SensorResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub type SensorListener = Arc<dyn SensorEventListener>;
pub struct SensorEvent<'a> {
    pub sensor: Arc<Sensor>,
    /// Borrowed for this synchronous Native callback; no per-event heap array or Java carrier.
    pub values: &'a [f32],
    pub accuracy: i32,
    pub timestamp: i64,
    pub first_event_after_discontinuity: bool,
}
pub trait SensorEventListener: Send + Sync + 'static {
    /// Original enclosing owner name used by SensorService's connection diagnostics.
    fn owner_name(&self) -> &str;
    fn on_sensor_changed(&self, event: &SensorEvent<'_>) -> SensorResult<()>;
    /// Only the external registration holds an inward listener's enclosing Android source.
    fn source_root(&self) -> SensorResult<Option<native_application_abi::SourceLease>> { Ok(None) }
    fn on_accuracy_changed(&self, _: &Sensor, _: i32) -> SensorResult<()> { Ok(()) }
    fn on_flush_completed(&self, _: &Sensor) -> SensorResult<()> { Ok(()) }
    fn on_additional_info(&self, _: &Sensor, _: i32, _: i32, _: &[f32], _: &[i32]) -> SensorResult<()> { Ok(()) }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
fn identity(listener: &SensorListener) -> usize { Arc::as_ptr(listener) as *const () as usize }
fn log(message: &str) { crate::native_log_output::error(crate::native_log_output::MAIN, "SensorManager", message); }

#[repr(C)]
pub(super) struct Event {
    pub(super) kind: i32,
    pub(super) handle: i32,
    pub(super) accuracy: i32,
    pub(super) info_type: i32,
    pub(super) serial: i32,
    pub(super) timestamp: i64,
    pub(super) values: [f32; 16],
    pub(super) integers: [i32; 16],
}
#[repr(C)]
pub(super) struct Callbacks {
    pub(super) begin: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) end: unsafe extern "C" fn(*mut c_void),
    pub(super) event: unsafe extern "C" fn(*mut c_void, *const Event) -> *mut c_void,
    pub(super) release: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    fn native_system_sensor_queue_create(manager: *mut c_void, queue: *const c_void,
        client: *const c_char, attribution: *const c_char, context: *mut c_void,
        callbacks: *const Callbacks, error: *mut i32) -> *mut c_void;
    fn native_system_sensor_queue_enable(queue: *mut c_void, sensor: i32, delay: i32, latency: i32) -> i32;
    fn native_system_sensor_queue_disable(queue: *mut c_void, sensor: i32) -> i32;
    fn native_system_sensor_queue_destroy(queue: *mut c_void);
}
struct NativeQueue(NonNull<c_void>);
unsafe impl Send for NativeQueue {}
unsafe impl Sync for NativeQueue {}
impl Drop for NativeQueue {
    fn drop(&mut self) { unsafe { native_system_sensor_queue_destroy(self.0.as_ptr()) }; }
}
#[derive(Default)]
struct State {
    active: BTreeMap<i32, bool>,
    event_lengths: BTreeMap<i32, usize>,
    accuracies: BTreeMap<i32, i32>,
    discontinuities: BTreeMap<i32, i32>,
}
pub(super) struct EventQueue {
    manager: Weak<SystemSensorManager>,
    listener: SensorListener,
    native: Mutex<Option<Arc<NativeQueue>>>,
    state: Mutex<State>,
    // Last: callback/queue/native teardown completes before its enclosing code can retire.
    _source: Option<native_application_abi::SourceLease>,
}
struct Lease { queue: Arc<EventQueue>, manager: Arc<SystemSensorManager> }
unsafe extern "C" fn begin(context: *mut c_void) -> *mut c_void {
    let Some(queue) = (*context.cast::<Weak<EventQueue>>()).upgrade() else { return std::ptr::null_mut(); };
    let Some(manager) = queue.manager.upgrade() else { return std::ptr::null_mut(); };
    Box::into_raw(Box::new(Lease { queue, manager })).cast()
}
unsafe extern "C" fn end(context: *mut c_void) { drop(Box::from_raw(context.cast::<Lease>())); }
unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<Weak<EventQueue>>())); }
unsafe extern "C" fn event(context: *mut c_void, event: *const Event) -> *mut c_void {
    let lease = &*context.cast::<Lease>();
    match lease.queue.dispatch(&lease.manager, &*event) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
static CALLBACKS: Callbacks = Callbacks { begin, end, event, release };

impl EventQueue {
    fn new(manager: &Arc<SystemSensorManager>, listener: SensorListener, looper: MessageQueue)
        -> SensorResult<Arc<Self>> {
        let name = CString::new(listener.owner_name())?;
        let source = listener.source_root()?;
        let queue = Arc::new(Self { manager: Arc::downgrade(manager), listener,
            native: Mutex::new(None), state: Mutex::new(State::default()), _source: source });
        let weak = Box::into_raw(Box::new(Arc::downgrade(&queue))).cast();
        let runtime = looper.into_owned_native_handle();
        let mut error = 0;
        // Existing system Context has no attribution tag. Do not create a second Context or
        // silently expose this current-path view as virtual/attributed Context support.
        let raw = unsafe { native_system_sensor_queue_create(manager.native.as_ptr(), runtime,
            name.as_ptr(), std::ptr::null(), weak, &CALLBACKS, &mut error) };
        // C++ borrowed this handle and retained its own reference on successful construction.
        unsafe { drop(MessageQueue::from_owned_native_handle(runtime)); }
        let raw = NonNull::new(raw).ok_or(match error {
            1 => "Cannot construct native SensorEventQueue.",
            2 => "MessageQueue is not initialized.",
            _ => "SensorEventQueue bridge omitted its construction result",
        })?;
        *lock(&queue.native) = Some(Arc::new(NativeQueue(raw)));
        Ok(queue)
    }
    fn native(&self) -> SensorResult<Arc<NativeQueue>> {
        lock(&self.native).clone().ok_or_else(|| "SensorEventQueue is disposed".into())
    }
    fn enable(&self, manager: &SystemSensorManager, sensor: &Sensor, delay: i32, latency: i32)
        -> SensorResult<i32> {
        let native = self.native()?;
        if matches!(sensor.sensor_type, 1 | 35 | 4 | 16 | 2 | 14)
            && delay < 5_000 && manager.package_debuggable {
            // Not exercised by gravity/light/proximity boot consumers. Never substitute
            // permission-granted or native success for the unconnected permission/Compat path.
            return Err("Sensor high-rate permission/Compat consumer is not implemented".into());
        }
        Ok(unsafe { native_system_sensor_queue_enable(native.0.as_ptr(), sensor.handle, delay, latency) })
    }
    fn add(&self, manager: &SystemSensorManager, sensor: &Sensor, delay: i32, latency: i32)
        -> SensorResult<bool> {
        {
            let mut state = lock(&self.state);
            if state.active.get(&sensor.handle).copied().unwrap_or(false) { return Ok(false); }
            state.active.insert(sensor.handle, true);
            // Original marks active before allocating its event (and before native enable).
            state.event_lengths.insert(sensor.handle, sensor.event_value_count(manager.target_sdk)?);
        }
        if self.enable(manager, sensor, delay, latency)? != 0
            && (latency == 0 || self.enable(manager, sensor, delay, 0)? != 0) {
            self.remove(sensor, false)?;
            return Ok(false);
        }
        Ok(true)
    }
    fn remove(&self, sensor: &Sensor, disable: bool) -> SensorResult<bool> {
        if !lock(&self.state).active.get(&sensor.handle).copied().unwrap_or(false) { return Ok(false); }
        if disable {
            let native = self.native()?;
            unsafe { native_system_sensor_queue_disable(native.0.as_ptr(), sensor.handle) };
        }
        let mut state = lock(&self.state);
        state.active.insert(sensor.handle, false);
        state.event_lengths.remove(&sensor.handle);
        Ok(true)
    }
    fn remove_all(&self, manager: &SystemSensorManager) -> SensorResult<()> {
        let handles: Vec<_> = lock(&self.state).active.iter().filter_map(|(handle, active)| active.then_some(*handle)).collect();
        for handle in handles {
            if let Some(sensor) = manager.sensor_for_handle(handle) { self.remove(&sensor, true)?; }
        }
        Ok(())
    }
    fn has_sensors(&self) -> bool { lock(&self.state).active.values().any(|value| *value) }
    fn dispose(&self) { let native = lock(&self.native).take(); drop(native); }
    fn dispatch(&self, manager: &SystemSensorManager, input: &Event) -> SensorResult<()> {
        let Some(sensor) = manager.sensor_for_handle(input.handle) else { return Ok(()); };
        if input.kind == 1 { return self.listener.on_flush_completed(&sensor); }
        if input.kind == 2 {
            return self.listener.on_additional_info(&sensor, input.info_type, input.serial,
                &input.values, &input.integers);
        }
        let length = match lock(&self.state).event_lengths.get(&input.handle).copied() {
            Some(length) => length, None => return Ok(()), // already unregistered pending event
        };
        let mut value = SensorEvent { sensor, values: &input.values[..length],
            accuracy: input.accuracy, timestamp: input.timestamp, first_event_after_discontinuity: false };
        let changed = {
            let mut state = lock(&self.state);
            let previous = state.accuracies.get(&input.handle).copied().unwrap_or(0);
            let changed = input.accuracy >= 0 && input.accuracy != previous;
            if changed { state.accuracies.insert(input.handle, input.accuracy); }
            changed
        };
        // No map/data lock spans a consumer. Accuracy may reenter unregister/register; the
        // already selected event still receives onSensorChanged, matching the original.
        if changed { self.listener.on_accuracy_changed(&value.sensor, value.accuracy)?; }
        if value.sensor.sensor_type == 37 {
            let count = if input.values[6].is_nan() { 0x7fc0_0000 } else { input.values[6].to_bits() } as i32;
            let mut state = lock(&self.state);
            let previous = state.discontinuities.get(&input.handle).copied().unwrap_or(0);
            if previous >= 0 && previous != count {
                state.discontinuities.insert(input.handle, count);
                value.first_event_after_discontinuity = true;
            }
        }
        self.listener.on_sensor_changed(&value)
    }
}

impl SystemSensorManager {
    pub fn register_listener(self: &Arc<Self>, listener: Option<SensorListener>, sensor: Option<&Sensor>,
        sampling_period_us: i32, handler: Option<&Handler>, latency_us: i32) -> SensorResult<bool> {
        let (Some(listener), Some(sensor)) = (listener, sensor) else { log("sensor or listener is null"); return Ok(false); };
        if sensor.reporting_mode() == 2 { log("Trigger Sensors should use the requestTriggerSensor."); return Ok(false); }
        let delay = match sampling_period_us { 0 => 0, 1 => 20_000, 2 => 66_667, 3 => 200_000, other => other };
        if delay < 0 || latency_us < 0 { log("maxBatchReportLatencyUs and delayUs should be non-negative"); return Ok(false); }
        if lock(&self.listeners).len() >= 128 {
            return Err("register failed, the sensor listeners size has exceeded the maximum limit 128".into());
        }
        let _monitor = self.listener_monitor.enter();
        let key = identity(&listener);
        let existing = lock(&self.listeners).get(&key).cloned();
        if let Some(queue) = existing { return queue.add(self, sensor, delay, latency_us); }
        let queue = EventQueue::new(self, listener, handler.map_or_else(|| self.main_queue.clone(), Handler::queue))?;
        if !queue.add(self, sensor, delay, latency_us)? { queue.dispose(); return Ok(false); }
        lock(&self.listeners).insert(key, queue);
        Ok(true)
    }
    pub fn unregister_listener(&self, listener: &SensorListener, sensor: Option<&Sensor>) -> SensorResult<()> {
        if sensor.map_or(false, |sensor| sensor.reporting_mode() == 2) { return Ok(()); }
        let _monitor = self.listener_monitor.enter();
        let key = identity(listener);
        let queue = lock(&self.listeners).get(&key).cloned();
        if let Some(queue) = queue {
            let removed = if let Some(sensor) = sensor { queue.remove(sensor, true)? }
                else { queue.remove_all(self)?; true };
            if removed && !queue.has_sensors() {
                lock(&self.listeners).remove(&key);
                queue.dispose();
            }
        }
        Ok(())
    }
}
