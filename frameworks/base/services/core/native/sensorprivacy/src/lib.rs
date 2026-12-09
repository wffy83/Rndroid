// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SensorPrivacy state restore/change/listener/persistence path.
//! Service constructor registrations, Binder/LocalService and boot/user wiring remain pending;
//! this module must not be published as a ready SensorPrivacyService by itself.
#![allow(missing_docs)]
mod persistence;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, elapsed_realtime_millis};
use crate::native_io_thread::IoThread;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Failure>;
pub type StateListener = Arc<dyn Fn(Key, SensorState) -> Result<()> + Send + Sync>;
pub type AllListener = Arc<dyn Fn(bool) -> Result<()> + Send + Sync>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
fn now() -> i64 { elapsed_realtime_millis() as i64 }
fn log_error(tag: &str, message: &str) { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, tag, message); }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SensorState { pub state_type: i32, pub last_change: i64 }
impl SensorState {
    pub fn new(enabled: bool) -> Self { Self { state_type: if enabled { 1 } else { 2 }, last_change: now() } }
    pub fn enabled(&self) -> bool { self.state_type == 1 }
    fn set_enabled(&mut self, enabled: bool) -> bool {
        let state_type = if enabled { 1 } else { 2 };
        if self.state_type == state_type { return false; }
        self.state_type = state_type;
        self.last_change = now();
        true
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Key { pub toggle_type: i32, pub user_id: i32, pub sensor: i32 }
impl Key {
    fn hash(&self) -> i32 { 31i32.wrapping_mul(31i32.wrapping_mul(self.toggle_type)
        .wrapping_add(self.user_id)).wrapping_add(self.sensor) }
}
// ArrayMap's signed hash order and collision insertion order are retained for forEachState
// callbacks and persistence. This is owner data, not a second shared collection framework.
#[derive(Clone, Default)]
struct StateMap(Vec<(Key, SensorState)>);
impl StateMap {
    fn get(&self, key: Key) -> Option<SensorState> { self.0.iter().find(|(k, _)| *k == key).map(|(_, state)| *state) }
    fn insert(&mut self, key: Key, state: SensorState) {
        if let Some((_, old)) = self.0.iter_mut().find(|(k, _)| *k == key) { *old = state; return; }
        let index = self.0.iter().position(|(k, _)| k.hash() > key.hash()).unwrap_or(self.0.len());
        self.0.insert(index, (key, state));
    }
}

struct AllState {
    all_enabled: bool,
    all_listener: Option<(Handler, AllListener)>,
}
struct State {
    states: StateMap,
    listener: Option<(Handler, StateListener)>,
}

pub struct SensorPrivacyStateController {
    monitor: Monitor,
    all: Arc<Mutex<AllState>>,
    state: Mutex<State>,
    files: Arc<persistence::Files>,
}
static INSTANCE: Mutex<Option<Arc<SensorPrivacyStateController>>> = Mutex::new(None);
// AllSensorStateController is independently initialized by the superclass before reading the
// toggle file, and survives a later subclass-construction failure. Do not reload/replace it.
static ALL_INSTANCE: Mutex<Option<Arc<Mutex<AllState>>>> = Mutex::new(None);

impl SensorPrivacyStateController {
    /// Original private getInstance. The user lookup is only consumed by legacy v0 migration.
    /// No Binder publication or readiness is implied by obtaining the restored state.
    pub fn get_instance(user_ids: &dyn Fn() -> Result<Vec<i32>>) -> Result<Arc<Self>> {
        if let Some(instance) = lock(&INSTANCE).as_ref() { return Ok(instance.clone()); }
        // No Rust data mutex spans I/O or calls to UserManagerInternal.
        let files = Arc::new(persistence::Files::new()?);
        let existing_all = lock(&ALL_INSTANCE).clone();
        let all = match existing_all {
            Some(all) => all,
            None => {
                let all = Arc::new(Mutex::new(AllState { all_enabled: files.read_all()?, all_listener: None }));
                *lock(&ALL_INSTANCE) = Some(all.clone());
                all
            }
        };
        let states = files.read_toggles(user_ids)?;
        let instance = Arc::new(Self { monitor: Monitor::new(), all, files,
            state: Mutex::new(State { states, listener: None }) });
        instance.persist_all()?;
        *lock(&INSTANCE) = Some(instance.clone());
        Ok(instance)
    }

    pub fn get_all_sensor_state(&self) -> bool {
        let _guard = self.monitor.enter();
        lock(&self.all).all_enabled
    }
    pub fn get_state(&self, key: Key) -> SensorState {
        let _guard = self.monitor.enter();
        lock(&self.state).states.get(key).unwrap_or_else(|| SensorState::new(false))
    }
    pub fn set_all_sensor_state(&self, enabled: bool) {
        let _guard = self.monitor.enter();
        let listener = {
            let mut state = lock(&self.all);
            if state.all_enabled == enabled { return; }
            state.all_enabled = enabled;
            state.all_listener.clone()
        };
        if let Some((handler, listener)) = listener {
            post(&handler, move || listener(enabled));
        }
        // Original setAllSensorState does not schedule persistence itself.
    }
    pub fn set_state(&self, key: Key, enabled: bool, callback_handler: &Handler,
        callback: impl FnOnce(bool) -> Result<()> + Send + 'static) -> Result<()> {
        let _guard = self.monitor.enter();
        let update = {
            let mut state = lock(&self.state);
            match state.states.get(key) {
                None if !enabled => None,
                None => {
                    let changed = SensorState::new(true);
                    state.states.insert(key, changed);
                    Some((changed, state.listener.clone()))
                }
                Some(mut changed) => {
                    if changed.set_enabled(enabled) {
                        state.states.insert(key, changed);
                        Some((changed, state.listener.clone()))
                    } else { None }
                }
            }
        };
        let changed = update.is_some();
        if let Some((value, listener)) = update {
            if let Some((handler, listener)) = listener { post(&handler, move || listener(key, value)); }
            self.schedule_toggles()?;
        }
        post(callback_handler, move || callback(changed));
        Ok(())
    }
    pub fn set_all_sensor_privacy_listener(&self, handler: Handler, listener: AllListener) -> Result<()> {
        let _guard = self.monitor.enter();
        let mut state = lock(&self.all);
        if state.all_listener.is_some() { return Err("Listener is already set".into()); }
        state.all_listener = Some((handler, listener));
        Ok(())
    }
    pub fn set_sensor_privacy_listener(&self, handler: Handler, listener: StateListener) -> Result<()> {
        let _guard = self.monitor.enter();
        let mut state = lock(&self.state);
        if state.listener.is_some() { return Err("Listener is already set".into()); }
        state.listener = Some((handler, listener));
        Ok(())
    }
    /// The original reentrant controller monitor spans callbacks, but Rust data borrows do not.
    pub fn for_each_state(&self, mut consumer: impl FnMut(Key, SensorState) -> Result<()>) -> Result<()> {
        let _guard = self.monitor.enter();
        let count = lock(&self.state).states.0.len();
        for index in 0..count {
            let (key, value) = lock(&self.state).states.0[index];
            consumer(key, value)?;
        }
        Ok(())
    }
    pub fn atomic<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _guard = self.monitor.enter();
        operation()
    }
    pub fn persist_all(&self) -> Result<()> {
        let _guard = self.monitor.enter();
        let enabled = lock(&self.all).all_enabled;
        let files = self.files.clone();
        post(&IoThread::process_shared()?.handler(), move || files.write_all(enabled));
        self.schedule_toggles()
    }
    fn schedule_toggles(&self) -> Result<()> {
        let snapshot = lock(&self.state).states.clone();
        let files = self.files.clone();
        post(&IoThread::process_shared()?.handler(), move || files.write_toggles(&snapshot));
        Ok(())
    }
}
fn post(handler: &Handler, callback: impl FnOnce() -> Result<()> + Send + 'static) {
    // sendMessage's false return on queue shutdown is ignored by the original controller.
    let _ = HandlerExecutor::new(handler).execute_fallible(move || callback().map_err(CallbackFailure::from_boxed));
}
