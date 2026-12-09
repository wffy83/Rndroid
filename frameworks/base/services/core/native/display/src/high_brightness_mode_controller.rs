// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/HighBrightnessModeController.java
// Copyright (C) 2020 The Android Open Source Project

//! HighBrightnessModeController state and callbacks on the display's power Looper.
#![allow(missing_docs)]
use crate::display_service::{
    display_brightness_controller::Changed,
    display_device_config::{DisplayDeviceConfig, HighBrightnessModeData, Result, failure},
    display_power_controller2::post_change,
    high_brightness_mode_metadata::{HbmEvent, HighBrightnessModeMetadata},
};
use binder::SpIBinder;
use native_framework::{
    native_content_runtime::{ContentObserverRegistration, ContentUri, NativeContentObserverTransport,
        allocate_content_observer_id},
    native_content_settings_client::NativeSettingsIntClient,
    native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, HandlerExecutor,
        MessageOptions, TypedEventDispatcher, uptime_millis},
    native_log_output::{self, SYSTEM},
};
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex, MutexGuard, Weak}};

const TAG: &str = "HighBrightnessModeController";
const HBM_OFF: i32 = 0;
const HBM_SUNLIGHT: i32 = 1;
const HBM_HDR: i32 = 2;
const STATS_OFF: i32 = 1;
const STATS_HDR: i32 = 2;
const STATS_SUNLIGHT: i32 = 3;

struct State {
    width: i32,
    height: i32,
    stats_id: i32,
    brightness: f32,
    unthrottled: f32,
    max_reason: i32,
    auto_enabled: bool,
    auto_off_by_state: bool,
    high_lux: bool,
    time_available: bool,
    low_power: bool,
    hdr_present: bool,
    desired_hdr_ratio: f32,
    mode: i32,
    stats_state: i32,
    metadata: Arc<Mutex<HighBrightnessModeMetadata>>,
    config: Arc<DisplayDeviceConfig>,
}

impl State {
    fn allowed(&self) -> bool {
        !self.hdr_present && self.auto_enabled && self.time_available && self.high_lux && !self.low_power
    }

    fn hdr_brightness(&self) -> f32 {
        self.config.hdr_brightness_from_sdr(self.brightness, self.desired_hdr_ratio)
            .unwrap_or_else(|| {
                let maximum = self.config.high_brightness_mode
                    .filter(|_| !self.allowed()).map_or(1.0, |hbm| hbm.transition_point);
                self.brightness / maximum
            })
    }

    fn record_session(&self, hbm: HighBrightnessModeData, now: i64) {
        let mut metadata = lock(&self.metadata);
        let running = metadata.running_start_time_millis;
        if self.brightness > hbm.transition_point && !self.hdr_present {
            if running == -1 { metadata.running_start_time_millis = now; }
        } else if running != -1 {
            metadata.events.push_front(HbmEvent { start_time_millis: running, end_time_millis: now });
            metadata.running_start_time_millis = -1;
        }
    }

    fn recalculate_time(&mut self, hbm: HighBrightnessModeData, now: i64) -> Option<i64> {
        let mut metadata = lock(&self.metadata);
        let running = &mut metadata.running_start_time_millis;
        if *running > now { *running = now; }
        let window_start = now - hbm.time_window_millis;
        let current = if *running > 0 { now - *running } else { 0 };
        metadata.events.retain(|event| event.end_time_millis >= window_start);
        let used = current + metadata.events.iter().map(|event|
            event.end_time_millis - event.start_time_millis.max(window_start)).sum::<i64>();
        let remaining = (hbm.time_max_millis - used).max(0);
        self.time_available = remaining >= hbm.time_min_millis ||
            (remaining > 0 && self.brightness > hbm.transition_point);
        if self.brightness > hbm.transition_point {
            Some(now + remaining + 1)
        } else if !self.time_available {
            metadata.events.back().map(|event| now + event.start_time_millis.max(window_start)
                + hbm.time_min_millis - window_start - remaining + 1)
        } else { None }
    }

    fn update_mode(&mut self) -> bool {
        let mut stats = STATS_OFF;
        let mut reason = 0;
        let mode = if let Some(hbm) = self.config.high_brightness_mode {
            let mode = if self.hdr_present { HBM_HDR } else if self.allowed() { HBM_SUNLIGHT } else { HBM_OFF };
            if mode == HBM_HDR && self.hdr_brightness() > hbm.transition_point { stats = STATS_HDR; }
            if mode == HBM_SUNLIGHT && self.brightness > hbm.transition_point { stats = STATS_SUNLIGHT; }
            if self.stats_state == STATS_SUNLIGHT && stats != STATS_SUNLIGHT {
                reason = if !self.auto_enabled && self.auto_off_by_state { 6 }
                    else if !self.auto_enabled { 7 }
                    else if !self.high_lux { 1 }
                    else if !self.time_available { 2 }
                    else if self.unthrottled > hbm.transition_point && self.brightness <= hbm.transition_point
                        && self.max_reason == 1 { 3 }
                    else if self.hdr_present { 4 }
                    else if self.low_power { 5 }
                    else if self.brightness <= hbm.transition_point { 9 }
                    else { 0 };
            }
            mode
        } else { HBM_OFF };
        if stats != self.stats_state {
            unsafe { native_display_hbm_state_changed(self.stats_id, stats, reason) };
            self.stats_state = stats;
        }
        std::mem::replace(&mut self.mode, mode) != mode
    }
}

extern "C" {
    fn native_display_hdr_register(token: *mut c_void, context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, i32, i32, i32, f32),
        release: unsafe extern "C" fn(*mut c_void), output: *mut *mut c_void) -> i32;
    fn native_display_hdr_unregister(handle: *mut c_void) -> i32;
    fn native_display_hbm_state_changed(display: i32, state: i32, reason: i32);
    fn native_display_hbm_brightness_changed(display: i32, value: f32);
}

struct HdrRegistration(NonNull<c_void>);
// Native sp is owned by this handle. SurfaceFlinger retains the original Binder while
// registered and concurrent callbacks independently retain the Binder through return.
unsafe impl Send for HdrRegistration {}
impl Drop for HdrRegistration {
    fn drop(&mut self) {
        let status = unsafe { native_display_hdr_unregister(self.0.as_ptr()) };
        if status != 0 {
            native_log_output::error(SYSTEM, TAG, &format!("Failed to unregister HDR listener: {status}"));
        }
    }
}

// ABI-INTEROP: onHdrLayerInfoChanged
unsafe extern "C" fn hdr_callback(context: *mut c_void, count: i32, width: i32, height: i32, ratio: f32) {
    let owner = &*context.cast::<Weak<HighBrightnessModeController>>();
    if let Some(owner) = owner.upgrade() {
        let target = owner.clone();
        if let Err(error) = post_change(&owner.handler, Arc::new(move ||
            target.hdr_changed(count, width, height, ratio))) {
            native_log_output::error(SYSTEM, TAG, &format!("Failed to post HDR callback: {error}"));
        }
    }
}
// ABI-INTEROP: SurfaceComposerClient::removeHdrLayerInfoListener
unsafe extern "C" fn hdr_release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<HighBrightnessModeController>>()));
}

struct Recalculate;
impl TypedEventDispatcher<Weak<HighBrightnessModeController>> for Recalculate {
    fn dispatch(&self, event: Weak<HighBrightnessModeController>) {
        self.try_dispatch(event).expect("HighBrightnessModeController callback");
    }
    fn try_dispatch(&self, event: Weak<HighBrightnessModeController>) -> std::result::Result<(), CallbackFailure> {
        if let Some(owner) = event.upgrade() { owner.recalculate().map_err(CallbackFailure::from_boxed)?; }
        Ok(())
    }
}

pub struct HighBrightnessModeController {
    handler: Handler,
    context: NativeApplicationContext,
    changed: Changed,
    state: Mutex<State>,
    timer: CallbackToken,
    hdr: Mutex<Option<HdrRegistration>>,
    power_observer: Mutex<Option<ContentObserverRegistration>>,
}

impl HighBrightnessModeController {
    #[allow(clippy::too_many_arguments)]
    pub fn new(handler: Handler, context: NativeApplicationContext, width: i32, height: i32,
        token: Option<&SpIBinder>, unique_id: &str, config: Arc<DisplayDeviceConfig>, changed: Changed,
        metadata: Arc<Mutex<HighBrightnessModeMetadata>>) -> Result<Arc<Self>> {
        let hbm = config.high_brightness_mode;
        let owner = Arc::new(Self { handler, context, changed, timer: CallbackToken::new(),
            hdr: Mutex::new(None), power_observer: Mutex::new(None),
            state: Mutex::new(State { width, height, stats_id: hash_code(unique_id), config, metadata,
                brightness: 0.0, unthrottled: 0.0, max_reason: 0, auto_enabled: false,
                auto_off_by_state: false, high_lux: false, time_available: false, low_power: false,
                hdr_present: false, desired_hdr_ratio: 1.0, mode: HBM_OFF, stats_state: STATS_OFF }) });
        if let Some(data) = hbm {
            owner.register_hdr(token)?;
            owner.recalculate()?;
            if !data.allow_in_low_power { owner.observe_low_power()?; }
        }
        Ok(owner)
    }

    fn register_hdr(self: &Arc<Self>, token: Option<&SpIBinder>) -> Result<()> {
        let Some(token) = token else { return Ok(()); };
        let mut handle = std::ptr::null_mut();
        let weak = Box::into_raw(Box::new(Arc::downgrade(self)));
        let status = unsafe { native_display_hdr_register(token.as_raw().cast(), weak.cast(),
            hdr_callback, hdr_release, &mut handle) };
        if status != 0 {
            return Err(failure("IllegalStateException", format!("Failed to register HDR listener: {status}")));
        }
        *lock(&self.hdr) = NonNull::new(handle).map(HdrRegistration);
        Ok(())
    }

    fn observe_low_power(self: &Arc<Self>) -> Result<()> {
        let weak = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |_| if let Some(owner) = weak.upgrade() {
                owner.update_low_power().map_err(CallbackFailure::from_boxed)
            } else { Ok(()) }))?;
        let resolver = self.context.content_resolver()?;
        *lock(&self.power_observer) = resolver.register_content_observer(
            native_framework::native_content_adapter::framework_content_service()?,
            &ContentUri::parse("content://settings/global/low_power")?, false, observer, -1,
            self.context.application_target_sdk()?)?;
        self.update_low_power()
    }

    fn update_low_power(&self) -> Result<()> {
        let low_power = NativeSettingsIntClient::from_resolver(self.context.content_resolver()?)
            .global("low_power", 0)? != 0;
        let changed = {
            let mut state = lock(&self.state);
            if state.low_power == low_power { return Ok(()); }
            state.low_power = low_power;
            state.update_mode()
        };
        if changed { (self.changed)()?; }
        Ok(())
    }

    fn hdr_changed(self: &Arc<Self>, count: i32, width: i32, height: i32, ratio: f32) -> Result<()> {
        {
            let mut state = lock(&self.state);
            let Some(data) = state.config.high_brightness_mode else { return Ok(()); };
            state.hdr_present = count > 0 && width.wrapping_mul(height) as f32 >=
                state.width.wrapping_mul(state.height) as f32 * data.minimum_hdr_percent_of_screen;
            state.desired_hdr_ratio = if state.hdr_present && ratio >= 1.0 { ratio } else { 1.0 };
            state.record_session(data, uptime_millis() as i64);
        }
        self.recalculate()
    }

    fn recalculate(self: &Arc<Self>) -> Result<()> {
        let (next, changed) = {
            let mut state = lock(&self.state);
            let next = state.config.high_brightness_mode.and_then(|data|
                state.recalculate_time(data, uptime_millis() as i64));
            (next, state.update_mode())
        };
        if let Some(next) = next {
            self.handler.remove_callbacks(self.timer, None);
            let options = MessageOptions { callback_token: Some(self.timer), ..MessageOptions::default() };
            match self.handler.typed(Arc::new(Recalculate)).send_at_time(Arc::downgrade(self), next as u64, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if changed { (self.changed)()?; }
        Ok(())
    }

    pub fn set_auto_brightness_enabled(self: &Arc<Self>, mode: i32) -> Result<()> {
        {
            let mut state = lock(&self.state);
            state.auto_off_by_state = mode == 3;
            if state.config.high_brightness_mode.is_none() || state.auto_enabled == (mode == 1) { return Ok(()); }
            state.auto_enabled = mode == 1;
            state.high_lux = false;
        }
        self.recalculate()
    }

    pub fn ambient_lux_changed(self: &Arc<Self>, lux: f32) -> Result<()> {
        {
            let mut state = lock(&self.state);
            let Some(data) = state.config.high_brightness_mode else { return Ok(()); };
            let high_lux = lux >= data.minimum_lux;
            if !state.auto_enabled || state.high_lux == high_lux { return Ok(()); }
            state.high_lux = high_lux;
        }
        self.recalculate()
    }

    pub fn brightness_changed(self: &Arc<Self>, brightness: f32, unthrottled: f32, reason: i32) -> Result<()> {
        {
            let mut state = lock(&self.state);
            let Some(data) = state.config.high_brightness_mode else { return Ok(()); };
            state.brightness = brightness;
            state.unthrottled = unthrottled;
            state.max_reason = reason;
            state.record_session(data, uptime_millis() as i64);
        }
        self.recalculate()
    }

    pub fn current_minimum(&self) -> f32 { 0.0 }
    pub fn current_maximum(&self) -> f32 {
        let state = lock(&self.state);
        if state.allowed() { 1.0 } else { state.config.high_brightness_mode.map_or(1.0, |data| data.transition_point) }
    }
    pub fn mode(&self) -> i32 { lock(&self.state).mode }
    pub fn transition_point(&self) -> f32 {
        lock(&self.state).config.high_brightness_mode.map_or(f32::INFINITY, |data| data.transition_point)
    }
    pub fn hdr_brightness(&self) -> f32 { lock(&self.state).hdr_brightness() }
    pub fn report_brightness(&self, value: f32) {
        unsafe { native_display_hbm_brightness_changed(lock(&self.state).stats_id, value) };
    }
    pub fn stop(&self) -> Result<()> {
        self.handler.remove_callbacks(self.timer, None);
        let hdr = lock(&self.hdr).take();
        drop(hdr);
        let observer = lock(&self.power_observer).take();
        if let Some(observer) = observer { observer.unregister()?; }
        Ok(())
    }
}

impl Drop for HighBrightnessModeController {
    fn drop(&mut self) {
        if let Err(error) = self.stop() { native_log_output::error(SYSTEM, TAG, &format!("HBM release: {error}")); }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }

fn hash_code(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
