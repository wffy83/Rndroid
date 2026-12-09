// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/CachedDeviceState.java
//   Copyright (C) 2018 The Android Open Source Project

//! Complete com.android.internal.os.CachedDeviceState.java unit.
//!
//! Holding table (target / relation / end): CachedDeviceState and Readonly -> Inner,
//! independent owning handles / final handle; Inner.stopwatches -> StopwatchState,
//! registered member / explicit close or final Inner release; TimeInStateStopwatch ->
//! Inner + same StopwatchState, outward inner-class escape / final escaped handle.
//! The registered body has no outer pointer: splitting the body from its escaped handle
//! removes the Java inner-class GC cycle without weakening any live escaped stopwatch.
//! close does not stop or invalidate. Drop does not silently unregister. Lists hold strong
//! registrations, not Weak entries. BinderCallsStats's existing close point is wired explicitly.
//! Locks: original list lock -> timer lock; timer methods never reacquire the list lock.
//! Reentrant timer calls (isRunning/elapsedTime) fold into the already-held scalar lock;
//! no user callback or destructor runs while it is held. No new thread or persistence.
//! §11: every original constructor/method/inner class covered; volatile branch retained;
//! no Binder/identity/permission change. Readonly is registered in the original LocalServices.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard,
};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn elapsed_realtime_millis() -> i64 {
    native_handler_runtime::elapsed_realtime_millis() as i64
}

#[derive(Default)]
struct StopwatchTimes {
    start_time_millis: i64,
    total_time_millis: i64,
}

struct StopwatchState {
    times: Mutex<StopwatchTimes>,
}

impl StopwatchState {
    fn new() -> Self {
        Self {
            times: Mutex::new(StopwatchTimes::default()),
        }
    }

    fn start(&self) {
        let mut times = lock(&self.times);
        if times.start_time_millis <= 0 {
            times.start_time_millis = elapsed_realtime_millis();
        }
    }

    fn stop(&self) {
        let mut times = lock(&self.times);
        if times.start_time_millis > 0 {
            let elapsed = elapsed_realtime_millis().wrapping_sub(times.start_time_millis);
            times.total_time_millis = times.total_time_millis.wrapping_add(elapsed);
            times.start_time_millis = 0;
        }
    }

    fn get_millis(&self) -> i64 {
        let times = lock(&self.times);
        let elapsed = if times.start_time_millis > 0 {
            elapsed_realtime_millis().wrapping_sub(times.start_time_millis)
        } else {
            0
        };
        times.total_time_millis.wrapping_add(elapsed)
    }

    fn reset(&self) {
        let mut times = lock(&self.times);
        times.total_time_millis = 0;
        times.start_time_millis = if times.start_time_millis > 0 {
            elapsed_realtime_millis()
        } else {
            0
        };
    }

    fn is_running(&self) -> bool {
        lock(&self.times).start_time_millis > 0
    }
}

struct Inner {
    screen_interactive: AtomicBool,
    charging: AtomicBool,
    stopwatches: Mutex<Vec<Arc<StopwatchState>>>,
}

/// Mutable CachedDeviceState instance owned by CachedDeviceStateService.
#[derive(Clone)]
pub struct CachedDeviceState(Arc<Inner>);

impl Default for CachedDeviceState {
    fn default() -> Self {
        Self::new()
    }
}

impl CachedDeviceState {
    /// Original safe defaults: charging=true suppresses collection and screen interactive=false.
    pub fn new() -> Self {
        Self::with_state(true, false)
    }

    /// Original VisibleForTesting constructor; no publication or stopwatch is created.
    pub fn with_state(charging: bool, screen_interactive: bool) -> Self {
        Self(Arc::new(Inner {
            screen_interactive: AtomicBool::new(screen_interactive),
            charging: AtomicBool::new(charging),
            stopwatches: Mutex::new(Vec::new()),
        }))
    }

    /// Updates the volatile screen-interactive value exposed by the read-only view.
    pub fn set_screen_interactive(&self, interactive: bool) {
        self.0
            .screen_interactive
            .store(interactive, Ordering::SeqCst);
    }

    /// Updates charging and starts or stops every currently registered on-battery stopwatch.
    pub fn set_charging(&self, charging: bool) {
        // Java performs a volatile read and then a separate write, not compare/exchange.
        if self.0.charging.load(Ordering::SeqCst) == charging {
            return;
        }
        self.0.charging.store(charging, Ordering::SeqCst);
        let stopwatches = lock(&self.0.stopwatches);
        for stopwatch in stopwatches.iter() {
            if charging {
                stopwatch.stop();
            } else {
                stopwatch.start();
            }
        }
    }

    /// Original getReadonlyClient: a new facade over this exact mutable state.
    pub fn get_readonly_client(&self) -> CachedDeviceStateReadonly {
        CachedDeviceStateReadonly(Arc::clone(&self.0))
    }

    /// Publishes the original Readonly LocalService; no second registry or method table.
    #[cfg(not(native_cached_device_state_standalone))]
    pub fn publish_readonly(&self) -> Result<(), String> {
        use crate::native_local_services::{add_typed_service, DuplicateService};
        match add_typed_service(SERVICE_NAME, Arc::new(self.get_readonly_client())) {
            0 => Ok(()),
            _ => Err(DuplicateService.to_string()),
        }
    }
}

#[cfg(not(native_cached_device_state_standalone))]
const SERVICE_NAME: &str = "com.android.internal.os.CachedDeviceState$Readonly";

/// Original nonstatic Readonly inner object, with an independent outward hold of its state.
#[derive(Clone)]
pub struct CachedDeviceStateReadonly(Arc<Inner>);
impl CachedDeviceStateReadonly {
    /// Original nullable LocalServices lookup. The existing registry owns an Arc<Readonly>.
    #[cfg(not(native_cached_device_state_standalone))]
    pub fn get() -> Option<Self> {
        crate::native_local_services::get_typed_service(SERVICE_NAME).map(|owner| {
            owner.downcast::<Self>().expect("CachedDeviceState.Readonly registration").as_ref().clone()
        })
    }
    /// Reads the original volatile charging field.
    pub fn is_charging(&self) -> bool {
        self.0.charging.load(Ordering::SeqCst)
    }
    /// Reads the original volatile screen field.
    pub fn is_screen_interactive(&self) -> bool {
        self.0.screen_interactive.load(Ordering::SeqCst)
    }
    /// Registers and starts under the same original list lock.
    pub fn create_time_on_battery_stopwatch(&self) -> TimeInStateStopwatch {
        let mut stopwatches = lock(&self.0.stopwatches);
        let state = Arc::new(StopwatchState::new());
        stopwatches.push(Arc::clone(&state));
        if !self.is_charging() {
            state.start();
        }
        TimeInStateStopwatch {
            owner: Arc::clone(&self.0),
            state,
        }
    }
}

/// Original stopwatch identity and independent inner-class escape. close only unregisters;
/// it does not stop, invalidate, or release this escaped object's enclosing state.
#[derive(Clone)]
pub struct TimeInStateStopwatch {
    owner: Arc<Inner>,
    state: Arc<StopwatchState>,
}
impl TimeInStateStopwatch {
    /// Accumulated elapsed-realtime milliseconds, including an active interval.
    pub fn get_millis(&self) -> i64 {
        self.state.get_millis()
    }
    /// Zeroes the total and, if running, restarts at current elapsed realtime.
    pub fn reset(&self) {
        self.state.reset();
    }
    /// Original VisibleForTesting observation.
    pub fn is_running(&self) -> bool {
        self.state.is_running()
    }
    /// Original idempotent identity removal; no clock mutation, even when running.
    pub fn close(&self) {
        let removed = {
            let mut stopwatches = lock(&self.owner.stopwatches);
            stopwatches
                .iter()
                .position(|entry| Arc::ptr_eq(entry, &self.state))
                .map(|index| stopwatches.remove(index))
        };
        drop(removed);
    }
}
