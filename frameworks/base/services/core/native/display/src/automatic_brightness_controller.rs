// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/AutomaticBrightnessController.java
// Copyright (C) 2014 The Android Open Source Project

//! AutomaticBrightnessController's ambient-light loop on the DPC Handler.

use super::{
    brightness_mapping_strategy::BrightnessMapping,
    config_resources as r,
    display_brightness_controller::{AutomaticBrightnessConversions, Changed},
    color::ColorDisplayService,
    display_device_config::{DisplayDeviceConfig, Result, Threshold, resource},
    high_brightness_mode_controller::HighBrightnessModeController,
    proximity_state_controller::find_sensor,
};
use native_framework::{
    native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
        TypedEventDispatcher, uptime_millis},
    native_sensor_manager_reference::{ListenerReference, SensorChanged, SensorManagerReference, SensorReference},
};
use std::{collections::VecDeque, sync::{Arc, Mutex, MutexGuard, OnceLock, Weak}};

const AMBIENT_PREDICTION_MILLIS: i64 = 100;
const SCREEN_OFF_SAMPLE_MAX_AGE: u64 = 1_500;

struct LightListener {
    owner: Weak<AutomaticBrightnessController>,
    screen_off: bool,
}
impl SensorChanged for LightListener {
    fn owner_name(&self) -> &'static str { "AutomaticBrightnessController" }
    fn changed(&self, values: &[f32], _: i64) -> std::result::Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let Some(&sample) = values.first() else { return Ok(()); };
        if self.screen_off {
            let mut state = lock(&owner.state);
            if state.screen_off_enabled { state.screen_off_value = sample as i32; }
            return Ok(());
        }
        {
            let mut state = lock(&owner.state);
            if !state.enabled { return Ok(()); }
            state.samples.push_back((uptime_millis() as i64, sample));
        }
        owner.update_ambient().map_err(CallbackFailure::from_boxed)
    }
}

struct AmbientUpdate;
impl TypedEventDispatcher<Weak<AutomaticBrightnessController>> for AmbientUpdate {
    fn dispatch(&self, event: Weak<AutomaticBrightnessController>) {
        self.try_dispatch(event).expect("AutomaticBrightnessController ambient update");
    }
    fn try_dispatch(&self, event: Weak<AutomaticBrightnessController>) -> std::result::Result<(), CallbackFailure> {
        if let Some(owner) = event.upgrade() { owner.update_ambient().map_err(CallbackFailure::from_boxed)?; }
        Ok(())
    }
}

struct State {
    enabled: bool,
    enabled_at: i64,
    use_initial_rate: bool,
    screen_off_enabled: bool,
    screen_off_disabled_at: u64,
    screen_off_value: i32,
    samples: VecDeque<(i64, f32)>,
    ambient_lux: Option<f32>,
    brightness: Option<f32>,
    adjustment: f32,
    normal_mapping: BrightnessMapping,
    idle_mapping: Option<BrightnessMapping>,
    idle: bool,
}

pub(super) struct AutomaticBrightnessController {
    sensors: SensorManagerReference,
    light: Option<SensorReference>,
    screen_off_light: Option<SensorReference>,
    listener: OnceLock<ListenerReference>,
    off_listener: OnceLock<ListenerReference>,
    handler: Handler,
    hbm: Arc<HighBrightnessModeController>,
    changed: Changed,
    timer: CallbackToken,
    config: Arc<DisplayDeviceConfig>,
    normal_rate: i32,
    initial_rate: i32,
    warmup: i64,
    brightening_debounce: i64,
    darkening_debounce: i64,
    reset_on_disable: bool,
    state: Mutex<State>,
}

impl AutomaticBrightnessController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(context: &NativeApplicationContext, config: Arc<DisplayDeviceConfig>,
        sensors: SensorManagerReference, handler: Handler, hbm: Arc<HighBrightnessModeController>,
        changed: Changed, normal_mapping: BrightnessMapping, idle_mapping: Option<BrightnessMapping>,
    ) -> Result<Arc<Self>> {
        let integer = |id| context.context_integer_classified(id).map_err(resource);
        let normal_rate = integer(r::CONFIG_AUTOBRIGHTNESSLIGHTSENSORRATE)?;
        let initial_rate = match integer(r::CONFIG_AUTOBRIGHTNESSINITIALLIGHTSENSORRATE)? {
            -1 => normal_rate, rate => rate,
        };
        let light = find_sensor(&sensors, Some(&config.global.ambient_sensor_type),
            Some(&config.global.ambient_sensor_name), 5);
        let screen_off_light = if let (Some((name, kind)), Some(_)) =
            (&config.screen_off_brightness_sensor, &config.screen_off_brightness_sensor_lux) {
            find_sensor(&sensors, kind.as_deref(), name.as_deref(), 0)
        } else { None };
        let warmup = i64::from(integer(r::CONFIG_LIGHTSENSORWARMUPTIME)?);
        let brightening_debounce = match config.auto_brightness_debounce_millis.0 {
            Some(value) => value, None => i64::from(integer(r::CONFIG_AUTOBRIGHTNESSBRIGHTENINGLIGHTDEBOUNCE)?),
        };
        let darkening_debounce = match config.auto_brightness_debounce_millis.1 {
            Some(value) => value, None => i64::from(integer(r::CONFIG_AUTOBRIGHTNESSDARKENINGLIGHTDEBOUNCE)?),
        };
        let reset_on_disable = context.context_boolean_classified(
            r::CONFIG_AUTOBRIGHTNESSRESETAMBIENTLUXAFTERWARMUP).map_err(resource)?;
        let owner = Arc::new(Self { sensors, light, screen_off_light, listener: OnceLock::new(),
            off_listener: OnceLock::new(), handler, hbm, changed, timer: CallbackToken::new(),
            config, normal_rate, initial_rate, warmup, brightening_debounce, darkening_debounce,
            reset_on_disable, state: Mutex::new(State { enabled: false, enabled_at: 0,
                use_initial_rate: false, screen_off_enabled: false, screen_off_disabled_at: 0,
                screen_off_value: -1, samples: VecDeque::new(), ambient_lux: None, brightness: None,
                adjustment: 0.0, normal_mapping, idle_mapping, idle: false }) });
        if owner.light.is_some() {
            let _ = owner.listener.set(owner.sensors.listener(Arc::new(LightListener {
                owner: Arc::downgrade(&owner), screen_off: false })));
        }
        if owner.screen_off_light.is_some() {
            let _ = owner.off_listener.set(owner.sensors.listener(Arc::new(LightListener {
                owner: Arc::downgrade(&owner), screen_off: true })));
        }
        Ok(owner)
    }

    pub(super) fn configure(&self, enable: bool, screen_off: bool, adjustment: f32) -> Result<()> {
        self.set_screen_off_sensor(screen_off)?;
        if let Some(listener) = self.listener.get() {
            let previous = lock(&self.state).enabled;
            if enable && !previous {
                let mut state = lock(&self.state);
                state.enabled = true;
                state.enabled_at = uptime_millis() as i64;
                state.use_initial_rate = self.initial_rate != self.normal_rate;
                drop(state);
                self.sensors.register(listener, self.light.as_ref(), self.initial_rate.saturating_mul(1000),
                    Some(&self.handler), 0)?;
            } else if previous && !enable {
                let mut state = lock(&self.state);
                state.enabled = false;
                state.samples.clear();
                if self.reset_on_disable { state.ambient_lux = None; }
                state.brightness = None;
                drop(state);
                self.handler.remove_callbacks(self.timer, None);
                self.sensors.unregister(listener)?;
            }
        }
        let mut state = lock(&self.state);
        if state.adjustment != adjustment {
            state.normal_mapping.set_adjustment(adjustment)?;
            if let Some(idle) = &mut state.idle_mapping { idle.set_adjustment(adjustment)?; }
            state.adjustment = adjustment;
            if let Some(lux) = state.ambient_lux {
                state.brightness = Some(mapping(&state).brightness(lux));
            }
        }
        Ok(())
    }

    fn set_screen_off_sensor(&self, enable: bool) -> Result<()> {
        let Some(listener) = self.off_listener.get() else { return Ok(()); };
        if lock(&self.state).screen_off_enabled == enable { return Ok(()); }
        if enable {
            let enabled = self.sensors.register(listener, self.screen_off_light.as_ref(), 3,
                Some(&self.handler), 0)?;
            let mut state = lock(&self.state);
            state.screen_off_enabled = enabled;
            state.screen_off_value = -1;
        } else {
            self.sensors.unregister(listener)?;
            let mut state = lock(&self.state);
            state.screen_off_enabled = false;
            state.screen_off_disabled_at = uptime_millis();
        }
        Ok(())
    }

    pub(super) fn brightness(&self) -> Option<f32> { lock(&self.state).brightness }

    pub(super) fn screen_off_brightness(&self) -> Option<f32> {
        let state = lock(&self.state);
        if !state.screen_off_enabled &&
            uptime_millis().saturating_sub(state.screen_off_disabled_at) > SCREEN_OFF_SAMPLE_MAX_AGE {
            return None;
        }
        let lux = *self.config.screen_off_brightness_sensor_lux.as_ref()?
            .get(usize::try_from(state.screen_off_value).ok()?)?;
        (lux >= 0).then(|| state.normal_mapping.brightness(lux as f32))
    }

    pub(super) fn set_idle(&self, idle: bool) -> Result<()> {
        let changed = {
            let mut state = lock(&self.state);
            if state.idle == idle || (idle && state.idle_mapping.is_none()) { return Ok(()); }
            state.idle = idle;
            let brightness = state.ambient_lux.map(|lux| mapping(&state).brightness(lux));
            std::mem::replace(&mut state.brightness, brightness) != brightness
        };
        if changed { (self.changed)()?; }
        Ok(())
    }

    fn update_ambient(self: &Arc<Self>) -> Result<()> {
        let now = uptime_millis() as i64;
        let (long, short) = self.config.ambient_horizon_millis;
        let (lux, brightness_changed, deadline, adjust_rate) = {
            let mut state = lock(&self.state);
            if !state.enabled || state.samples.is_empty() { return Ok(()); }
            prune(&mut state.samples, now - i64::from(long));
            let ready_at = state.enabled_at + self.warmup;
            if state.ambient_lux.is_none() && now < ready_at {
                (None, false, ready_at, false)
            } else {
                let thresholds = &self.config.global.thresholds;
                let first = if state.idle { 4 } else { 0 };
                let fast = ambient_lux(&state.samples, now, short, long).max(0.0);
                let (new_lux, mut deadline) = if let Some(old) = state.ambient_lux {
                    let bright = hysteresis(&thresholds[first + 2], old, true);
                    let dark = hysteresis(&thresholds[first + 3], old, false);
                    let slow = ambient_lux(&state.samples, now, long, long);
                    let (up, down) = self.transitions(&state.samples, now, bright, dark);
                    let change = (slow >= bright && fast >= bright && up <= now) ||
                        (slow <= dark && fast <= dark && down <= now);
                    (change.then_some(fast), up.min(down))
                } else { (Some(fast), now) };
                let mut changed = false;
                if let Some(ambient) = new_lux {
                    state.ambient_lux = Some(ambient);
                    let value = mapping(&state).brightness(ambient);
                    if state.brightness.is_none_or(|old|
                        value >= hysteresis(&thresholds[first], old, true) ||
                        value <= hysteresis(&thresholds[first + 1], old, false)) {
                        changed = state.brightness != Some(value);
                        state.brightness = Some(value);
                    }
                    let (up, down) = self.transitions(&state.samples, now,
                        hysteresis(&thresholds[first + 2], ambient, true),
                        hysteresis(&thresholds[first + 3], ambient, false));
                    deadline = up.min(down);
                }
                let deadline = if deadline > now { deadline } else { now + i64::from(self.normal_rate.max(1)) };
                let adjust = std::mem::take(&mut state.use_initial_rate);
                (new_lux, changed, deadline, adjust)
            }
        };
        if adjust_rate {
            let listener = self.listener.get().expect("light sensor listener");
            self.sensors.unregister(listener)?;
            self.sensors.register(listener, self.light.as_ref(), self.normal_rate.saturating_mul(1000),
                Some(&self.handler), 0)?;
        }
        if let Some(lux) = lux { self.hbm.ambient_lux_changed(lux)?; }
        if brightness_changed { (self.changed)()?; }
        self.handler.remove_callbacks(self.timer, None);
        let options = MessageOptions { callback_token: Some(self.timer), ..MessageOptions::default() };
        match self.handler.typed(Arc::new(AmbientUpdate)).send_at_time(Arc::downgrade(self), deadline as u64, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
        }
    }

    fn transitions(&self, samples: &VecDeque<(i64, f32)>, now: i64, bright: f32, dark: f32) -> (i64, i64) {
        let bright_since = samples.iter().rev().take_while(|point| point.1 > bright)
            .last().map_or(now, |point| point.0);
        let dark_since = samples.iter().rev().take_while(|point| point.1 < dark)
            .last().map_or(now, |point| point.0);
        (bright_since + self.brightening_debounce, dark_since + self.darkening_debounce)
    }

    pub(super) fn stop(&self) -> Result<()> {
        let adjustment = lock(&self.state).adjustment;
        self.configure(false, false, adjustment)
    }

    pub(super) fn update_reduce_bright_colors(&self, color: &ColorDisplayService,
        nits: &native_framework::ControlPoints) -> Result<()> {
        let Some(brightness) = self.config.global.mapping.brightness.as_ref() else { return Ok(()); };
        let adjusted = color.reduce_bright_colors_curve(nits.as_slice());
        let mut state = lock(&self.state);
        let adjustment = state.adjustment;
        state.normal_mapping.update_nits(&adjusted, brightness, adjustment)?;
        if let Some(idle) = &mut state.idle_mapping {
            idle.update_nits(&adjusted, brightness, adjustment)?;
        }
        if let Some(lux) = state.ambient_lux {
            state.brightness = Some(mapping(&state).brightness(lux));
        }
        Ok(())
    }
}

impl AutomaticBrightnessConversions for AutomaticBrightnessController {
    fn convert_to_nits(&self, brightness: f32) -> f32 {
        self.config.global.nits_from_backlight(self.config.global.backlight_from_brightness(brightness))
    }

    fn convert_to_adjusted_nits(&self, brightness: f32) -> f32 {
        mapping(&lock(&self.state)).adjusted_nits(brightness)
    }

    fn convert_to_float_scale(&self, nits: f32) -> f32 {
        let mapping = &self.config.global.mapping;
        mapping.nits_to_backlight.as_ref().map_or(f32::NAN, |spline|
            mapping.backlight_to_brightness.interpolate(spline.interpolate(nits)))
    }
}

fn mapping(state: &State) -> &BrightnessMapping {
    if state.idle { state.idle_mapping.as_ref().unwrap_or(&state.normal_mapping) }
    else { &state.normal_mapping }
}

fn prune(samples: &mut VecDeque<(i64, f32)>, horizon_start: i64) {
    while samples.get(1).is_some_and(|point| point.0 <= horizon_start) { samples.pop_front(); }
    if let Some(sample) = samples.front_mut() { sample.0 = sample.0.max(horizon_start); }
}

fn ambient_lux(samples: &VecDeque<(i64, f32)>, now: i64, horizon: i32, intercept: i32) -> f32 {
    let integral = |x: i64| x as f32 * (x as f32 * 0.5 + intercept as f32);
    let start = now - i64::from(horizon);
    let (mut sum, mut total, mut end) = (0.0, 0.0, AMBIENT_PREDICTION_MILLIS);
    for (time, lux) in samples.iter().rev().copied() {
        let delta = time.max(start) - now;
        let weight = integral(end) - integral(delta);
        sum += lux * weight;
        total += weight;
        if time <= start { break; }
        end = delta;
    }
    sum / total
}

fn hysteresis(threshold: &Threshold, value: f32, bright: bool) -> f32 {
    let index = threshold.levels.partition_point(|level| *level <= value).saturating_sub(1);
    let relative = threshold.percentages[index] / 100.0;
    let delta = (value * relative).max(threshold.minimum);
    if bright { value + delta } else { (value - delta).max(0.0) }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
