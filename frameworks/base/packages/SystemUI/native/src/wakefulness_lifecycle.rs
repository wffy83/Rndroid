// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WakefulnessLifecycle, its captured DisplayMetrics object and live observer passes.
use crate::dump_manager::{DumpManager, Dumpable};
use native_context_sdk::Context;
use native_display_metrics_object_client::DisplayMetrics;
use native_handler_runtime::CallbackFailure;
use native_wallpaper_service_client::WallpaperService;
use std::sync::{Arc, Mutex, MutexGuard};

pub const ASLEEP: i32 = 0;
pub const WAKING: i32 = 1;
pub const AWAKE: i32 = 2;
pub const GOING_TO_SLEEP: i32 = 3;
const TRACE_TAG_APP: u64 = 1 << 12;

pub trait WakefulnessObserver: Send + Sync {
    fn on_started_waking_up(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_finished_waking_up(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_post_finished_waking_up(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_started_going_to_sleep(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_finished_going_to_sleep(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
#[derive(Clone, Copy)]
pub struct Point { pub x: i32, pub y: i32 }
struct State {
    wakefulness: i32,
    wake_reason: i32,
    wake_time: i64,
    wake_origin: Option<Point>,
    sleep_reason: i32,
    sleep_origin: Option<Point>,
}
pub struct WakefulnessLifecycle {
    context: Context,
    metrics: DisplayMetrics,
    wallpaper: Option<WallpaperService>,
    state: Mutex<State>,
    observers: Mutex<Vec<Arc<dyn WakefulnessObserver>>>,
}
impl Dumpable for WakefulnessLifecycle {}
impl WakefulnessLifecycle {
    pub fn new(context: Context, wallpaper: Option<WallpaperService>, dump: &DumpManager)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original Context assignment before Resources/DisplayMetrics evaluation. The nullable
        // WallpaperManager is the actual injected Stub.asInterface result, not a guessed miss.
        let metrics = resources(&context)?.display_metrics()?;
        let lifecycle = Arc::new(Self { context, metrics, wallpaper,
            // SystemClockImpl's empty constructor carries no clock state/worker/cache.
            state: Mutex::new(State { wakefulness: AWAKE, wake_reason: 0, wake_time: -1,
                wake_origin: None, sleep_reason: 0, sleep_origin: None }),
            observers: Mutex::new(Vec::new()) });
        dump.register_dumpable("WakefulnessLifecycle", lifecycle.clone())?;
        Ok(lifecycle)
    }
    pub fn wakefulness(&self) -> i32 { lock(&self.state).wakefulness }
    pub fn last_wake_reason(&self) -> i32 { lock(&self.state).wake_reason }
    pub fn last_wake_time(&self) -> i64 { lock(&self.state).wake_time }
    pub fn last_sleep_reason(&self) -> i32 { lock(&self.state).sleep_reason }
    pub fn add_observer(&self, observer: Arc<dyn WakefulnessObserver>) {
        lock(&self.observers).push(observer);
    }
    pub fn remove_observer(&self, observer: &Arc<dyn WakefulnessObserver>) {
        let retired = {
            let mut observers = lock(&self.observers);
            // ArrayList.remove removes the first equal actual observer; these observers
            // retain Object identity, independent of a non-unique trait vtable.
            observers.iter().position(|entry| std::ptr::eq(
                Arc::as_ptr(entry) as *const (), Arc::as_ptr(observer) as *const ()))
                .map(|index| observers.remove(index))
        };
        drop(retired);
    }
    pub fn dispatch_started_waking_up(&self, reason: i32) -> Result<(), CallbackFailure> {
        if self.wakefulness() == WAKING { return Ok(()); }
        self.set_wakefulness(WAKING);
        lock(&self.state).wake_reason = reason;
        lock(&self.state).wake_time = native_system_clock_client::uptime_millis();
        lock(&self.state).wake_origin = None;
        let point = self.origin(reason == 1)?; // WAKE_REASON_POWER_BUTTON
        lock(&self.state).wake_origin = Some(point);
        if let Some(wallpaper) = &self.wallpaper {
            let extras = native_bundle_object_client::Bundle::new();
            self.remote_catch(wallpaper.notify_waking_up(point.x, point.y, Some(&extras)))?;
        }
        self.dispatch(|observer| observer.on_started_waking_up())
    }
    pub fn dispatch_finished_waking_up(&self) -> Result<(), CallbackFailure> {
        if self.wakefulness() == AWAKE { return Ok(()); }
        self.set_wakefulness(AWAKE);
        self.dispatch(|observer| observer.on_finished_waking_up())?;
        // A separate live pass, including list changes from the complete first pass.
        self.dispatch(|observer| observer.on_post_finished_waking_up())
    }
    pub fn dispatch_started_going_to_sleep(&self, reason: i32) -> Result<(), CallbackFailure> {
        if self.wakefulness() == GOING_TO_SLEEP { return Ok(()); }
        self.set_wakefulness(GOING_TO_SLEEP);
        lock(&self.state).sleep_reason = reason;
        lock(&self.state).sleep_origin = None;
        let point = self.origin(reason == 4)?; // GO_TO_SLEEP_REASON_POWER_BUTTON
        lock(&self.state).sleep_origin = Some(point);
        if let Some(wallpaper) = &self.wallpaper {
            let extras = native_bundle_object_client::Bundle::new();
            self.remote_catch(wallpaper.notify_going_to_sleep(point.x, point.y, Some(&extras)))?;
        }
        self.dispatch(|observer| observer.on_started_going_to_sleep())
    }
    pub fn dispatch_finished_going_to_sleep(&self) -> Result<(), CallbackFailure> {
        if self.wakefulness() == ASLEEP { return Ok(()); }
        self.set_wakefulness(ASLEEP);
        self.dispatch(|observer| observer.on_finished_going_to_sleep())
    }
    fn set_wakefulness(&self, state: i32) {
        lock(&self.state).wakefulness = state;
        native_trace_client::trace_counter(TRACE_TAG_APP, Some("wakefulness"), i64::from(state));
    }
    fn origin(&self, power_button: bool) -> Result<Point, CallbackFailure> {
        if !power_button {
            return Ok(Point { x: self.metrics.width_pixels() / 2, y: self.metrics.height_pixels() });
        }
        let portrait = resources(&self.context)?.configuration()?.orientation() == 1;
        if portrait {
            let x = self.metrics.width_pixels();
            let y = resources(&self.context)?.dimension(
                crate::resources::PHYSICAL_POWER_BUTTON_CENTER_SCREEN_LOCATION_Y)
                .map_err(|failure| failure.into_callback_failure())?;
            Ok(Point { x, y })
        } else {
            let x = resources(&self.context)?.dimension(
                crate::resources::PHYSICAL_POWER_BUTTON_CENTER_SCREEN_LOCATION_Y)
                .map_err(|failure| failure.into_callback_failure())?;
            let y = self.metrics.height_pixels();
            Ok(Point { x, y })
        }
    }
    fn remote_catch(&self, result: Result<(), native_binder_failure_sdk::BinderTransactionFailure>)
        -> Result<(), CallbackFailure> {
        match result {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception =>
                native_throwable_sdk::print_callback_failure(&failure.failure),
            Err(failure) => Err(failure.failure),
        }
    }
    fn dispatch(&self, callback: impl Fn(&dyn WakefulnessObserver) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let observer = {
                let observers = lock(&self.observers);
                if index >= observers.len() { break; }
                observers[index].clone()
            };
            callback(&*observer)?;
            index += 1;
        }
        Ok(())
    }
}
fn resources(context: &Context) -> Result<native_context_sdk::Resources, CallbackFailure> {
    context.context_resources().map_err(|failure| failure.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
