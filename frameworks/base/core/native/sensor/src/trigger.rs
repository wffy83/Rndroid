// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemSensorManager one-shot listener map and TriggerEventQueue.
//! A trigger is removed without native disable before invoking the listener.

use super::{Sensor, SystemSensorManager, SensorResult};
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeMap, ffi::{c_char, c_void, CString}, ptr::NonNull,
    sync::{Arc, Mutex, MutexGuard, Weak}};

pub type SensorTriggerListener = Arc<dyn SensorTriggerEvent>;
pub struct SensorTrigger<'a> {
    pub sensor: Arc<Sensor>,
    pub values: &'a [f32],
    pub timestamp: i64,
}
pub trait SensorTriggerEvent: Send + Sync + 'static {
    fn owner_name(&self) -> &str;
    fn on_trigger(&self, event: &SensorTrigger<'_>) -> SensorResult<()>;
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
fn identity(listener: &SensorTriggerListener) -> usize {
    Arc::as_ptr(listener) as *const () as usize
}

use super::events::{Callbacks, Event};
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
}
pub(super) struct TriggerEventQueue {
    manager: Weak<SystemSensorManager>,
    listener: SensorTriggerListener,
    native: Mutex<Option<Arc<NativeQueue>>>,
    state: Mutex<State>,
}
struct Lease { queue: Arc<TriggerEventQueue>, manager: Arc<SystemSensorManager> }
unsafe extern "C" fn begin(context: *mut c_void) -> *mut c_void {
    let Some(queue) = (*context.cast::<Weak<TriggerEventQueue>>()).upgrade() else {
        return std::ptr::null_mut();
    };
    let Some(manager) = queue.manager.upgrade() else { return std::ptr::null_mut(); };
    Box::into_raw(Box::new(Lease { queue, manager })).cast()
}
unsafe extern "C" fn end(context: *mut c_void) { drop(Box::from_raw(context.cast::<Lease>())); }
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<TriggerEventQueue>>()));
}
unsafe extern "C" fn event(context: *mut c_void, event: *const Event) -> *mut c_void {
    let lease = &*context.cast::<Lease>();
    match lease.queue.dispatch(&lease.manager, &*event) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
static CALLBACKS: Callbacks = Callbacks { begin, end, event, release };

impl TriggerEventQueue {
    fn new(manager: &Arc<SystemSensorManager>, listener: SensorTriggerListener)
        -> SensorResult<Arc<Self>> {
        let name = CString::new(listener.owner_name())?;
        let queue = Arc::new(Self { manager: Arc::downgrade(manager), listener,
            native: Mutex::new(None), state: Mutex::new(State::default()) });
        let weak = Box::into_raw(Box::new(Arc::downgrade(&queue))).cast();
        let runtime = manager.main_queue.clone().into_owned_native_handle();
        let mut error = 0;
        let raw = unsafe { native_system_sensor_queue_create(manager.native.as_ptr(), runtime,
            name.as_ptr(), std::ptr::null(), weak, &CALLBACKS, &mut error) };
        unsafe { drop(native_handler_runtime::MessageQueue::from_owned_native_handle(runtime)); }
        let raw = NonNull::new(raw).ok_or(match error {
            1 => "Cannot construct native TriggerEventQueue.",
            2 => "MessageQueue is not initialized.",
            _ => "TriggerEventQueue bridge omitted its construction result",
        })?;
        *lock(&queue.native) = Some(Arc::new(NativeQueue(raw)));
        Ok(queue)
    }
    fn native(&self) -> SensorResult<Arc<NativeQueue>> {
        lock(&self.native).clone().ok_or_else(|| "TriggerEventQueue is disposed".into())
    }
    fn add(&self, manager: &SystemSensorManager, sensor: &Sensor) -> SensorResult<bool> {
        {
            let mut state = lock(&self.state);
            if state.active.get(&sensor.handle).copied().unwrap_or(false) { return Ok(false); }
            state.active.insert(sensor.handle, true);
            state.event_lengths.insert(sensor.handle, sensor.event_value_count(manager.target_sdk)?);
        }
        if unsafe { native_system_sensor_queue_enable(self.native()?.0.as_ptr(), sensor.handle, 0, 0) } != 0 {
            self.remove(sensor, false)?;
            return Ok(false);
        }
        Ok(true)
    }
    fn remove(&self, sensor: &Sensor, disable: bool) -> SensorResult<bool> {
        if !lock(&self.state).active.get(&sensor.handle).copied().unwrap_or(false) {
            return Ok(false);
        }
        if disable {
            unsafe { native_system_sensor_queue_disable(self.native()?.0.as_ptr(), sensor.handle) };
        }
        let mut state = lock(&self.state);
        state.active.insert(sensor.handle, false);
        state.event_lengths.remove(&sensor.handle);
        Ok(true)
    }
    fn remove_all(&self, manager: &SystemSensorManager) -> SensorResult<()> {
        let handles: Vec<_> = lock(&self.state).active.iter()
            .filter_map(|(handle, active)| active.then_some(*handle)).collect();
        for handle in handles {
            if let Some(sensor) = manager.sensor_for_handle(handle) { self.remove(&sensor, true)?; }
        }
        Ok(())
    }
    fn has_sensors(&self) -> bool { lock(&self.state).active.values().any(|active| *active) }
    fn dispose(&self) { drop(lock(&self.native).take()); }
    fn dispatch(&self, manager: &SystemSensorManager, input: &Event) -> SensorResult<()> {
        if input.kind != 0 { return Ok(()); }
        let Some(sensor) = manager.sensor_for_handle(input.handle) else { return Ok(()); };
        let Some(length) = lock(&self.state).event_lengths.get(&input.handle).copied() else {
            // The original logs an absent TriggerEvent rather than dispatching a stale event.
            crate::native_log_output::error(crate::native_log_output::MAIN, "SensorManager",
                "Error: Trigger Event is null for Sensor");
            return Ok(());
        };
        let values = input.values[..length].to_vec();
        let timestamp = input.timestamp;
        // The sensor service auto-disables one-shot sensors. Remove the same listener and
        // dispose the queue before callback, but do not send native disable again.
        manager.cancel_trigger_sensor(&self.listener, Some(&sensor), false)?;
        self.listener.on_trigger(&SensorTrigger { sensor, values: &values, timestamp })
    }
}

impl SystemSensorManager {
    pub fn request_trigger_sensor(self: &Arc<Self>, listener: SensorTriggerListener,
        sensor: Option<&Sensor>) -> SensorResult<bool> {
        let Some(sensor) = sensor else { return Err("sensor cannot be null".into()); };
        if sensor.reporting_mode() != 2 { return Ok(false); }
        if lock(&self.trigger_listeners).len() >= 128 {
            return Err("request failed, the trigger listeners size has exceeded the maximum limit 128".into());
        }
        let _monitor = self.trigger_monitor.enter();
        let key = identity(&listener);
        let existing = lock(&self.trigger_listeners).get(&key).cloned();
        if let Some(queue) = existing { return queue.add(self, sensor); }
        let queue = TriggerEventQueue::new(self, listener)?;
        if !queue.add(self, sensor)? { queue.dispose(); return Ok(false); }
        lock(&self.trigger_listeners).insert(key, queue);
        Ok(true)
    }
    pub fn cancel_trigger_sensor(&self, listener: &SensorTriggerListener,
        sensor: Option<&Sensor>, disable: bool) -> SensorResult<bool> {
        if sensor.map_or(false, |sensor| sensor.reporting_mode() != 2) { return Ok(false); }
        let _monitor = self.trigger_monitor.enter();
        let key = identity(listener);
        let queue = lock(&self.trigger_listeners).get(&key).cloned();
        let Some(queue) = queue else { return Ok(false); };
        let removed = if let Some(sensor) = sensor { queue.remove(sensor, disable)? }
            else { queue.remove_all(self)?; true };
        if removed && !queue.has_sensors() {
            lock(&self.trigger_listeners).remove(&key);
            queue.dispose();
        }
        Ok(removed)
    }
}
