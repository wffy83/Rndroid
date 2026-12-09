// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Director BrightnessObserver and its light-listener/filter lifecycle.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_sensor_manager_reference::{SensorChanged, SensorReference};
use native_framework::native_display_manager_internal::SensorManagerReference;
use observers::DisplayObserverKind;

struct LightListener(Weak<DirectorInner>);
impl SensorChanged for LightListener {
    fn owner_name(&self) -> &'static str {
        "com.android.server.display.mode.DisplayModeDirector$BrightnessObserver$LightSensorEventListener"
    }
    fn changed(&self, values: &[f32], _timestamp: i64) -> std::result::Result<(), CallbackFailure> {
        let value = values.first().copied().ok_or_else(||
            native_framework::native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &"length=0; index=0".to_utf16_vec())))?;
        let owner = DisplayModeDirector::from_inner(self.0.upgrade().expect("published Director"));
        owner.light_sensor_changed(value).map_err(callback_error)
    }
}
impl DisplayModeDirector {
    pub(super) fn observe_brightness(&self, sensors: Option<SensorManagerReference>) -> Result<()> {
        lock(&self.state).brightness.sensor_manager = sensors.clone();
        if let Some(manager) = sensors {
            lock(&self.state).brightness.listener = Some(manager.listener(Arc::new(LightListener(self.self_reference.clone()))));
        }
        let brightness = self.brightness_info(0)?.map(|info|
            native_framework::native_brightness_conversion_client::float_to_int(info.adjusted_brightness)).unwrap_or(-1);
        lock(&self.state).brightness.brightness = brightness;
        let low_display = self.config_thresholds("peak_refresh_rate_brightness_thresholds")?;
        let low_ambient = self.config_thresholds("peak_refresh_rate_ambient_thresholds")?;
        if compatible(&low_display, &low_ambient) {
            let mut state = lock(&self.state);
            state.brightness.low_display = low_display;
            state.brightness.low_ambient = low_ambient;
        }
        let high_display = self.config_thresholds("fixed_refresh_rate_high_display_brightness_thresholds")?;
        let high_ambient = self.config_thresholds("fixed_refresh_rate_high_ambient_brightness_thresholds")?;
        if compatible(&high_display, &high_ambient) {
            let mut state = lock(&self.state);
            state.brightness.high_display = high_display;
            state.brightness.high_ambient = high_ambient;
        }
        let low = self.device_config.get_int(NAMESPACE, "refresh_rate_in_zone", -1).map_err(device_config_failure)?;
        if low != -1 { lock(&self.state).brightness.low_rate = low; }
        let high = self.device_config.get_int(NAMESPACE, "refresh_rate_in_high_zone", -1).map_err(device_config_failure)?;
        if high != -1 { lock(&self.state).brightness.high_rate = high; }
        self.brightness_restart()?;
        self.listen_device_config()?;
        self.register_display_observer(DisplayObserverKind::Brightness, &self._observer_handler, 4 | 8)
    }
    pub(super) fn config_thresholds(&self, name: &str) -> Result<Thresholds> {
        let value = self.device_config.get_string(NAMESPACE, name).map_err(device_config_failure)?;
        match value { Some(value) => Ok(parse_int_array(&value)?.map(Arc::new)), None => Ok(None) }
    }
    pub(super) fn brightness_refresh_rate_setting(&self, minimum: f32, maximum: f32) -> Result<()> {
        let changeable = maximum - minimum > 1.0 && maximum > 60.0;
        if lock(&self.state).brightness.refresh_rate_changeable != changeable {
            lock(&self.state).brightness.refresh_rate_changeable = changeable;
            self.brightness_sensor_status()?;
            if !changeable { self.update_vote(-1, 1, None)?; self.update_vote(-1, 11, None)?; }
        }
        Ok(())
    }
    pub(super) fn brightness_low_power(&self, low: bool) -> Result<()> {
        if lock(&self.state).brightness.low_power != low {
            lock(&self.state).brightness.low_power = low;
            self.brightness_sensor_status()?;
        }
        Ok(())
    }
    pub(super) fn brightness_restart(&self) -> Result<()> {
        {
            let mut state = lock(&self.state);
            let brightness = &mut state.brightness;
            brightness.observe_low_display = brightness.low_rate > 0 && has_valid(&brightness.low_display)?;
            brightness.observe_low_ambient = brightness.low_rate > 0 && has_valid(&brightness.low_ambient)?;
            brightness.observe_high_display = brightness.high_rate > 0 && has_valid(&brightness.high_display)?;
            brightness.observe_high_ambient = brightness.high_rate > 0 && has_valid(&brightness.high_ambient)?;
        }
        let ambient = { let state = lock(&self.state);
            state.brightness.observe_low_ambient || state.brightness.observe_high_ambient };
        if ambient {
            if let Some(sensor) = self.find_light_sensor() {
                let changed = !same_sensor(lock(&self.state).brightness.light_sensor.as_ref(), Some(&sensor));
                if changed {
                    let filter = ambient_filter::AmbientFilter::new(&self.context)?;
                    let mut state = lock(&self.state);
                    state.brightness.filter = Some(filter);
                    state.brightness.light_sensor = Some(sensor);
                }
            }
        } else {
            let mut state = lock(&self.state);
            state.brightness.filter = None;
            state.brightness.light_sensor = None;
        }
        self.brightness_sensor_status()?;
        let _monitor = self.monitor.enter();
        self.brightness_vote()
    }
    fn find_light_sensor(&self) -> Option<SensorReference> {
        let (manager, kind, name) = {
            let state = lock(&self.state);
            (state.brightness.sensor_manager.clone()?, state.brightness.sensor_type.clone(), state.brightness.sensor_name.clone())
        };
        if name.as_deref() == Some("") && kind.as_deref() == Some("") { return None; }
        let named = name.as_ref().map_or(false, |value| !value.is_empty());
        let typed = kind.as_ref().map_or(false, |value| !value.is_empty());
        if named || typed {
            if let Some(sensor) = manager.all_sensors().into_iter().find(|sensor|
                (!named || sensor.matches_name(name.as_deref().expect("specified name")))
                && (!typed || sensor.matches_type(kind.as_deref().expect("specified type")))) { return Some(sensor); }
        }
        manager.default_sensor(5)
    }
    fn brightness_sensor_status(&self) -> Result<()> {
        let (manager, listener, should_register, sensor, registered, token) = {
            let state = lock(&self.state); let brightness = &state.brightness;
            let (Some(manager), Some(listener)) = (&brightness.sensor_manager, &brightness.listener) else { return Ok(()); };
            (manager.clone(), listener.clone(),
                (brightness.observe_low_ambient || brightness.observe_high_ambient)
                    && brightness.display_state == 2 && !brightness.low_power && brightness.refresh_rate_changeable,
                brightness.light_sensor.clone(), brightness.registered_sensor.clone(), brightness.inject_token)
        };
        if should_register {
            if same_sensor(registered.as_ref(), sensor.as_ref()) { return Ok(()); }
            if registered.is_some() {
                self._observer_handler.remove_callbacks(token, None);
                manager.unregister(&listener)?;
                lock(&self.state).brightness.registered_sensor = None;
            }
            manager.register(&listener, sensor.as_ref(), 250_000, Some(&self._observer_handler), 0)?;
            lock(&self.state).brightness.registered_sensor = sensor;
        } else {
            self._observer_handler.remove_callbacks(token, None);
            manager.unregister(&listener)?;
            lock(&self.state).brightness.registered_sensor = None;
        }
        Ok(())
    }
    pub(super) fn brightness_display_event(&self, id: i32, event: i32) -> Result<()> {
        if event != 2 || id != 0 { return Ok(()); }
        if let Some(display) = self.context.display_manager()?.get_display(0)? {
            let state = display.state()?;
            if lock(&self.state).brightness.display_state != state {
                lock(&self.state).brightness.display_state = state;
                self.brightness_sensor_status()?;
            }
        }
        let brightness = self.brightness_info(0)?.map(|info|
            native_framework::native_brightness_conversion_client::float_to_int(info.adjusted_brightness)).unwrap_or(-1);
        let _monitor = self.monitor.enter();
        if lock(&self.state).brightness.brightness != brightness {
            lock(&self.state).brightness.brightness = brightness;
            self.brightness_vote()?;
        }
        Ok(())
    }
    fn brightness_vote(&self) -> Result<()> {
        let (refresh, switching) = {
            let state = lock(&self.state); let brightness = &state.brightness;
            if !brightness.refresh_rate_changeable || brightness.brightness < 0 { return Ok(()); }
            let low = brightness.low_rate > 0 && (brightness.observe_low_display || brightness.observe_low_ambient)
                && inside_zone(brightness.brightness, brightness.ambient_lux, &brightness.low_display, &brightness.low_ambient, false)?;
            let high = brightness.high_rate > 0 && (brightness.observe_high_display || brightness.observe_high_ambient)
                && inside_zone(brightness.brightness, brightness.ambient_lux, &brightness.high_display, &brightness.high_ambient, true)?;
            let rate = if high { Some(brightness.high_rate) } else if low { Some(brightness.low_rate) } else { None };
            (rate.map(|rate| Vote::physical(rate as f32, rate as f32)), rate.map(|_| Vote::disable_switching()))
        };
        self.update_vote(-1, 1, refresh)?;
        self.update_vote(-1, 11, switching)
    }
    fn light_sensor_changed(&self, value: f32) -> Result<()> {
        let (low_changed, high_changed, token) = {
            let mut state = lock(&self.state); let brightness = &mut state.brightness;
            brightness.last_sensor_data = value;
            let low = different_zone(value, brightness.ambient_lux, &brightness.low_ambient)?;
            let high = different_zone(value, brightness.ambient_lux, &brightness.high_ambient)?;
            if (low && value < brightness.ambient_lux) || (high && value > brightness.ambient_lux) {
                if let Some(filter) = brightness.filter.as_mut() { filter.clear(); }
            }
            (low, high, brightness.inject_token)
        };
        let now = native_framework::native_system_clock_client::uptime_millis();
        {
            let mut state = lock(&self.state); let brightness = &mut state.brightness;
            brightness.timestamp = native_system_time::current_time_millis();
            if let Some(filter) = brightness.filter.as_mut() { filter.add(now, value); }
        }
        self._observer_handler.remove_callbacks(token, None);
        self.process_sensor_data(now)?;
        // Compare against the post-filter ambient lux, as the original processSensorData
        // call may already have changed it at this point.
        let updated = lock(&self.state).brightness.ambient_lux;
        if (low_changed && value > updated) || (high_changed && value < updated) { self.post_inject()?; }
        Ok(())
    }
    fn process_sensor_data(&self, now: i64) -> Result<()> {
        {
            let mut state = lock(&self.state); let brightness = &mut state.brightness;
            brightness.ambient_lux = match brightness.filter.as_mut() {
                Some(filter) => filter.estimate(now), None => brightness.last_sensor_data,
            };
        }
        let _monitor = self.monitor.enter();
        self.brightness_vote()
    }
    fn post_inject(&self) -> Result<()> {
        let token = lock(&self.state).brightness.inject_token;
        let _ = unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            self._observer_handler.clone().into_owned_native_handle(),
            Some(Arc::new(LightInject { owner: self.clone(), token })), 250) }?;
        Ok(())
    }
    pub(super) fn inject_sensor_data(&self) -> Result<()> {
        self.process_sensor_data(native_framework::native_system_clock_client::uptime_millis())?;
        let changed = {
            let state = lock(&self.state); let brightness = &state.brightness;
            different_zone(brightness.last_sensor_data, brightness.ambient_lux, &brightness.low_ambient)?
                || different_zone(brightness.last_sensor_data, brightness.ambient_lux, &brightness.high_ambient)?
        };
        if changed { self.post_inject()?; }
        Ok(())
    }
}
fn same_sensor(a: Option<&SensorReference>, b: Option<&SensorReference>) -> bool {
    match (a, b) { (None, None) => true, (Some(a), Some(b)) => a.reference.as_ptr() == b.reference.as_ptr(), _ => false }
}
fn compatible(a: &Thresholds, b: &Thresholds) -> bool {
    match (a, b) { (Some(a), Some(b)) => a.len() == b.len(), _ => false }
}
fn different_zone(a: f32, b: f32, thresholds: &Thresholds) -> Result<bool> {
    let thresholds = thresholds.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
    Ok(thresholds.iter().any(|value| {
        let value = *value as f32;
        (a <= value && b > value) || (a > value && b <= value)
    }))
}
fn inside_zone(brightness: i32, lux: f32, display: &Thresholds, ambient: &Thresholds, high: bool) -> Result<bool> {
    let display = display.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
    let ambient = ambient.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
    for (index, display_threshold) in display.iter().copied().enumerate() {
        let ambient_threshold = ambient.get(index).copied().ok_or_else(||
            native_framework::native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
        let display_match = if high { brightness >= display_threshold } else { brightness <= display_threshold };
        let ambient_match = if high { lux >= ambient_threshold as f32 } else { lux <= ambient_threshold as f32 };
        if (ambient_match || ambient_threshold < 0) && (display_match || display_threshold < 0)
            && (ambient_threshold >= 0 || display_threshold >= 0) { return Ok(true); }
    }
    Ok(false)
}
