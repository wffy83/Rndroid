// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/utils/AlarmQueue.java
// Copyright (C) 2021 The Android Open Source Project

//! Android 14 com.android.server.utils.AlarmQueue: one listener for many keyed alarms.

#[cfg(not(native_services_image))]
extern crate self as native_alarm_queue;

use native_framework::native_alarm_manager_client::OnAlarmListener;
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, MessageOptions, MessageQueue,
    TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use std::{cell::UnsafeCell, fmt, marker::PhantomData, sync::{Arc, Mutex}};

const NOT_SCHEDULED: i64 = -1;
const SIGNIFICANT_CHANGE_MS: i64 = 60_000;
const SERVICE_RETRY_MS: u64 = 30_000;

/// The original abstract isForUser method of each concrete AlarmQueue subclass.
pub trait AlarmKey: Clone + Eq + Send + Sync + 'static {
    /// Tests the user portion of this queue's key.
    fn is_for_user(&self, user: i32) -> bool;
}
impl AlarmKey for (i32, String) {
    fn is_for_user(&self, user: i32) -> bool { self.0 == user }
}

/// Negative minimum spacing is the original constructor/setter argument error.
#[derive(Debug)]
pub struct NegativeInterval;
impl fmt::Display for NegativeInterval {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("min time between alarms must be non-negative")
    }
}
impl std::error::Error for NegativeInterval {}

/// Setup failure before a concrete subclass may schedule an alarm.
#[derive(Debug)]
pub enum AlarmQueueError {
    /// This concrete subclass already installed its expiry callback.
    CallbackAlreadySet,
    /// The concrete subclass has not installed its expiry callback.
    CallbackMissing,
    /// AlarmManager's direct-listener Binder identity could not be allocated.
    ListenerAllocation,
}
impl fmt::Display for AlarmQueueError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::CallbackAlreadySet => "AlarmQueue expiry callback already installed",
            Self::CallbackMissing => "AlarmQueue expiry callback is not installed",
            Self::ListenerAllocation => "AlarmQueue listener allocation failed",
        })
    }
}
impl std::error::Error for AlarmQueueError {}

struct State<K> { alarms: Vec<(K, i64)>, minimum_ms: i64, trigger_elapsed: i64 }
struct Registration<K> {
    expired: Arc<dyn Fn(Vec<K>) -> Result<(), CallbackFailure> + Send + Sync>,
    listener: OnAlarmListener,
}
enum Event<K: AlarmKey> {
    Schedule(Arc<AlarmQueue<K>>),
    Cancel(Arc<AlarmQueue<K>>),
}
struct Dispatcher<K>(PhantomData<K>);
impl<K: AlarmKey> TypedEventDispatcher<Event<K>> for Dispatcher<K> {
    fn dispatch(&self, event: Event<K>) {
        self.try_dispatch(event).expect("AlarmQueue Handler callback failed");
    }
    fn try_dispatch(&self, event: Event<K>) -> Result<(), CallbackFailure> {
        match event {
            Event::Schedule(queue) => queue.run_schedule(),
            Event::Cancel(queue) => queue.run_cancel(),
        }
    }
}

/// Original per-instance mLock, keyed queue, Handler and direct-listener identity.
pub struct AlarmQueue<K: AlarmKey> {
    context: NativeApplicationContext,
    handler: TypedHandler<Event<K>>,
    lock: Monitor,
    state: UnsafeCell<State<K>>,
    registration: Mutex<Option<Registration<K>>>,
    schedule_token: CallbackToken,
    alarm_tag: String,
    dump_title: String,
    exact: bool,
}
// State is accessed only with the original recursive mLock held. Callback and AlarmManager
// invocations happen after dropping that guard; the one-time registration has a separate lock.
unsafe impl<K: AlarmKey> Send for AlarmQueue<K> {}
unsafe impl<K: AlarmKey> Sync for AlarmQueue<K> {}

impl<K: AlarmKey> AlarmQueue<K> {
    /// Constructs the original Handler without fetching AlarmManager or starting a timer.
    pub fn new(context: NativeApplicationContext, looper: MessageQueue, alarm_tag: String,
        dump_title: String, exact: bool, minimum_ms: i64) -> Result<Self, NegativeInterval> {
        let lock = Monitor::new();
        let dump_title = dump_title.trim_matches(|ch: char| ch <= '\u{20}').to_owned();
        let handler = looper.create_handler(false, false);
        if minimum_ms < 0 { return Err(NegativeInterval); }
        Ok(Self { context, handler: handler.typed(Arc::new(Dispatcher::<K>(PhantomData))),
            lock, state: UnsafeCell::new(State { alarms: Vec::new(),
                minimum_ms, trigger_elapsed: NOT_SCHEDULED }), registration: Mutex::new(None),
            schedule_token: CallbackToken::new(), alarm_tag, dump_title, exact })
    }

    /// Installs one concrete processExpiredAlarms override and its Binder listener identity.
    pub fn set_expiry_callback(self: &Arc<Self>,
        expired: Arc<dyn Fn(Vec<K>) -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), AlarmQueueError> {
        let mut slot = self.registration.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() { return Err(AlarmQueueError::CallbackAlreadySet); }
        let listener = OnAlarmListener::for_owner(self, |queue| queue.on_alarm());
        *slot = Some(Registration { expired, listener });
        Ok(())
    }

    /// Replaces one key's elapsed-realtime alarm; no other key is copied to AlarmManager.
    pub fn add_alarm(self: &Arc<Self>, key: K, alarm_time_elapsed: i64)
        -> Result<(), AlarmQueueError> {
        if self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            return Err(AlarmQueueError::CallbackMissing);
        }
        let _guard = self.lock.enter();
        let state = unsafe { &mut *self.state.get() };
        let count = state.alarms.len();
        state.alarms.retain(|(other, _)| other != &key);
        let removed = count != state.alarms.len();
        state.alarms.push((key, alarm_time_elapsed));
        if state.trigger_elapsed == NOT_SCHEDULED || removed
            || alarm_time_elapsed < state.trigger_elapsed {
            self.set_next_locked(state, native_framework::native_system_clock_client::elapsed_realtime());
        }
        Ok(())
    }

    /// Removes one key, rescheduling only if the queue actually changed.
    pub fn remove_alarm_for_key(self: &Arc<Self>, key: &K) {
        self.remove_alarms_if(|other| other == key);
    }

    /// Removes every key belonging to this Android user.
    pub fn remove_alarms_for_user_id(self: &Arc<Self>, user: i32) {
        self.remove_alarms_if(|key| key.is_for_user(user));
    }

    /// The original protected removeAlarmsIf operation used by concrete subclasses.
    pub fn remove_alarms_if(self: &Arc<Self>, mut predicate: impl FnMut(&K) -> bool) {
        let _guard = self.lock.enter();
        let state = unsafe { &mut *self.state.get() };
        let count = state.alarms.len();
        state.alarms.retain(|(key, _)| !predicate(key));
        if count != state.alarms.len() {
            self.set_next_locked(state, native_framework::native_system_clock_client::elapsed_realtime());
        }
    }

    /// Removes all keys and posts the cancellation Runnable even if the queue was empty.
    pub fn remove_all_alarms(self: &Arc<Self>) {
        let _guard = self.lock.enter();
        let state = unsafe { &mut *self.state.get() };
        state.alarms.clear();
        self.set_next_locked(state, 0);
    }

    /// Reads the original minimum spacing under mLock.
    pub fn min_time_between_alarms_ms(&self) -> i64 {
        let _guard = self.lock.enter();
        unsafe { (*self.state.get()).minimum_ms }
    }

    /// Changes spacing without immediately moving an already scheduled alarm.
    pub fn set_min_time_between_alarms_ms(&self, minimum_ms: i64)
        -> Result<(), NegativeInterval> {
        if minimum_ms < 0 { return Err(NegativeInterval); }
        let _guard = self.lock.enter();
        unsafe { (*self.state.get()).minimum_ms = minimum_ms; }
        Ok(())
    }

    /// Returns this concrete subclass's retained dump title.
    pub fn dump_title(&self) -> &str { &self.dump_title }

    fn set_next_locked(self: &Arc<Self>, state: &mut State<K>, floor: i64) {
        let Some((_, earliest)) = state.alarms.iter().min_by_key(|(_, when)| *when) else {
            let _ = self.handler.send(Event::Cancel(Arc::clone(self)), MessageOptions::default());
            state.trigger_elapsed = NOT_SCHEDULED;
            return;
        };
        let next = floor.max(*earliest);
        let threshold = SIGNIFICANT_CHANGE_MS.min(state.minimum_ms);
        let prior = state.trigger_elapsed;
        if prior == NOT_SCHEDULED || next < prior.saturating_sub(threshold) || prior < next {
            state.trigger_elapsed = next;
            let _ = self.handler.send(Event::Schedule(Arc::clone(self)), MessageOptions {
                callback_token: Some(self.schedule_token), ..MessageOptions::default()
            });
        }
    }

    fn listener(&self) -> Result<OnAlarmListener, CallbackFailure> {
        self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|registration| registration.listener.clone())
            .ok_or_else(|| CallbackFailure::new(AlarmQueueError::CallbackMissing))
    }

    fn run_schedule(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.handler.handler().remove_callbacks(self.schedule_token, None);
        let manager = self.context.alarm_manager().map_err(status_to_callback_failure)?;
        let Some(manager) = manager else {
            // getSystemService can be null before AlarmManager publication; retry 30s.
            let _ = self.handler.send_delayed(Event::Schedule(Arc::clone(&self)),
                SERVICE_RETRY_MS, MessageOptions {
                    callback_token: Some(self.schedule_token), ..MessageOptions::default()
                });
            return Ok(());
        };
        let (trigger, minimum) = {
            let _guard = self.lock.enter();
            let state = unsafe { &*self.state.get() };
            (state.trigger_elapsed, state.minimum_ms)
        };
        if trigger == NOT_SCHEDULED { return Ok(()); }
        let listener = self.listener()?;
        let window = if self.exact { 0 } else { minimum / 2 };
        manager.set_listener(3, trigger, window, 0, Some(&self.alarm_tag), &listener,
            Some(self.handler.handler()), None).map_err(status_to_callback_failure)
    }

    fn run_cancel(self: Arc<Self>) -> Result<(), CallbackFailure> {
        // Original cancellation does not retry an absent AlarmManager.
        if let Some(manager) = self.context.alarm_manager().map_err(status_to_callback_failure)? {
            manager.cancel_listener(&self.listener()?).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }

    fn on_alarm(self: Arc<Self>) -> Result<(), CallbackFailure> {
        let expired = {
            let _guard = self.lock.enter();
            let state = unsafe { &mut *self.state.get() };
            let now = native_framework::native_system_clock_client::elapsed_realtime();
            let mut expired = Vec::new();
            loop {
                let next = state.alarms.iter().enumerate().min_by_key(|(_, (_, when))| *when);
                let Some((index, (_, when))) = next else { break };
                if *when > now { break; }
                expired.push(state.alarms.remove(index).0);
            }
            let floor = now.saturating_add(state.minimum_ms);
            self.set_next_locked(state, floor);
            expired
        };
        // Never call the subclass with mLock held.
        if !expired.is_empty() {
            let callback = self.registration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().map(|registration| Arc::clone(&registration.expired))
                .ok_or_else(|| CallbackFailure::new(AlarmQueueError::CallbackMissing))?;
            callback(expired)?;
        }
        Ok(())
    }
}
