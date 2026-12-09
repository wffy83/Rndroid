// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceConfigDisplaySettings listener: reads on android.bg, then posts the
//! original ordered messages to Director's async Handler. No second config cache exists.
use super::*;
impl DisplayModeDirector {
    pub(super) fn listen_device_config(&self) -> Result<()> {
        let weak = self.self_reference.clone();
        let listener: Arc<native_device_config_read::HandlerListener> = Arc::new(move |_properties| {
            let owner = DisplayModeDirector::from_inner(weak.upgrade().expect("published Director"));
            owner.read_device_config_change().map_err(callback_error)
        });
        let registration = self.device_config.register_handler_namespace_listener(NAMESPACE,
            native_framework::native_handler_runtime::HandlerExecutor::new(
                &BackgroundThread::process_shared()?.handler()), listener).map_err(device_config_failure)?;
        *lock(&self.observers.device_config) = Some(registration);
        Ok(())
    }
    fn read_device_config_change(&self) -> Result<()> {
        let peak = self.device_config.get_float(NAMESPACE, "peak_refresh_rate_default", -1.0)
            .map_err(device_config_failure)?;
        self.config_message(3, ConfigMessage::Peak((peak != -1.0).then_some(peak)))?;
        let low_display = self.config_thresholds("peak_refresh_rate_brightness_thresholds")?;
        let low_ambient = self.config_thresholds("peak_refresh_rate_ambient_thresholds")?;
        let low_rate = self.device_config.get_int(NAMESPACE, "refresh_rate_in_zone", -1).map_err(device_config_failure)?;
        self.config_message(2, ConfigMessage::LowThresholds(low_display, low_ambient))?;
        self.config_message(4, ConfigMessage::LowRate(low_rate))?;
        let high_display = self.config_thresholds("fixed_refresh_rate_high_display_brightness_thresholds")?;
        let high_ambient = self.config_thresholds("fixed_refresh_rate_high_ambient_brightness_thresholds")?;
        let high_rate = self.device_config.get_int(NAMESPACE, "refresh_rate_in_high_zone", -1).map_err(device_config_failure)?;
        self.config_message(6, ConfigMessage::HighThresholds(high_display, high_ambient))?;
        self.config_message(5, ConfigMessage::HighRate(high_rate))?;
        let _monitor = self.monitor.enter();
        let config = lock(&self.state).config.clone();
        let sunlight = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMSUNLIGHT, |v| v.global.default_refresh_rate_hbm_sunlight)?;
        let sunlight = self.hbm_rate("refresh_rate_in_hbm_sunlight", sunlight)?;
        self.config_message(7, ConfigMessage::HbmSunlight(sunlight))?;
        let hdr = self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINHBMHDR, |v| v.global.default_refresh_rate_hbm_hdr)?;
        let hdr = self.hbm_rate("refresh_rate_in_hbm_hdr", hdr)?;
        self.config_message(8, ConfigMessage::HbmHdr(hdr))
    }
    fn config_message(&self, what: i32, message: ConfigMessage) -> Result<()> {
        match message {
            ConfigMessage::LowRate(value) | ConfigMessage::HighRate(value)
                | ConfigMessage::HbmSunlight(value) | ConfigMessage::HbmHdr(value) => self.send_message(what, value, None),
            ConfigMessage::Peak(None) => self.send_message(what, 0, None),
            value => self.send_message(what, 0, Some(DirectorObject {
                value: DirectorObjectValue::Config(value), token: ObjectToken::new() })),
        }
    }
    pub(super) fn config_changed(&self, change: ConfigMessage) -> Result<()> {
        match change {
            ConfigMessage::Peak(value) => {
                let _monitor = self.monitor.enter();
                if let Some(value) = value {
                    if lock(&self.state).settings.default_peak != value {
                        lock(&self.state).settings.default_peak = value;
                        self.refresh_rate_settings()?;
                    }
                } else {
                    let config = lock(&self.state).config.clone();
                    let peak = self.integer(&config, r::CONFIG_DEFAULTPEAKREFRESHRATE, |v| v.global.default_peak_refresh_rate)?;
                    lock(&self.state).settings.default_peak = peak as f32;
                    self.refresh_rate_settings()?;
                }
                Ok(())
            },
            ConfigMessage::LowThresholds(display, ambient) => self.changed_thresholds(display, ambient, false),
            ConfigMessage::HighThresholds(display, ambient) => self.changed_thresholds(display, ambient, true),
            ConfigMessage::LowRate(rate) => self.changed_zone_rate(rate, false),
            ConfigMessage::HighRate(rate) => self.changed_zone_rate(rate, true),
            ConfigMessage::HbmSunlight(rate) => self.changed_hbm_rate(rate, false),
            ConfigMessage::HbmHdr(rate) => self.changed_hbm_rate(rate, true),
        }
    }
    fn changed_thresholds(&self, display: Thresholds, ambient: Thresholds, high: bool) -> Result<()> {
        let valid = match (&display, &ambient) { (Some(a), Some(b)) => a.len() == b.len(), _ => false };
        let config = if valid { None } else {
                let _monitor = self.monitor.enter();
                lock(&self.state).config.clone()
        };
        // Original fallback explicitly does NOT retry DeviceConfig. Each returned array
        // is assigned immediately: a later ambient load/print failure keeps display's effect.
        let display = if valid { display } else { match &config {
                Some(config) => Some(if high { config.global.higher_zone.display.clone() } else { config.global.lower_zone.display.clone() }),
                None => resource_thresholds(&self.context, if high {
                    r::CONFIG_HIGHDISPLAYBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE
                } else { r::CONFIG_BRIGHTNESSTHRESHOLDSOFPEAKREFRESHRATE })?,
        }};
        { let mut state = lock(&self.state);
            if high { state.brightness.high_display = display; }
            else { state.brightness.low_display = display; } }
        let ambient = if valid { ambient } else { match &config {
                Some(config) => Some(if high { config.global.higher_zone.ambient.clone() } else { config.global.lower_zone.ambient.clone() }),
                None => resource_thresholds(&self.context, if high {
                    r::CONFIG_HIGHAMBIENTBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE
                } else { r::CONFIG_AMBIENTTHRESHOLDSOFPEAKREFRESHRATE })?,
        }};
        { let mut state = lock(&self.state);
            if high { state.brightness.high_ambient = ambient; }
            else { state.brightness.low_ambient = ambient; } }
        self.brightness_restart()
    }
    fn changed_zone_rate(&self, rate: i32, high: bool) -> Result<()> {
        if rate == -1 {
            {
                let _monitor = self.monitor.enter();
                let config = lock(&self.state).config.clone();
                let actual = if high { self.integer(&config, r::CONFIG_FIXEDREFRESHRATEINHIGHZONE, |v| v.global.higher_zone.refresh_rate)? }
                    else { self.integer(&config, r::CONFIG_DEFAULTREFRESHRATEINZONE, |v| v.global.lower_zone.refresh_rate)? };
                let mut state = lock(&self.state);
                if high { state.brightness.high_rate = actual; } else { state.brightness.low_rate = actual; }
            }
            return self.brightness_restart(); // Original restart occurs outside Director.mLock.
        }
        let old = { let state = lock(&self.state); if high { state.brightness.high_rate } else { state.brightness.low_rate } };
        if rate != old {
            { let mut state = lock(&self.state);
                if high { state.brightness.high_rate = rate; } else { state.brightness.low_rate = rate; } }
            self.brightness_restart()?;
        }
        Ok(())
    }
    fn changed_hbm_rate(&self, rate: i32, hdr: bool) -> Result<()> {
        let old = { let state = lock(&self.state); if hdr { state.hbm.hdr_rate } else { state.hbm.sunlight_rate } };
        if old != rate {
            { let mut state = lock(&self.state);
                if hdr { state.hbm.hdr_rate = rate; } else { state.hbm.sunlight_rate = rate; } }
            let ids: Vec<_> = lock(&self.observers.hbm).modes.keys().copied().collect();
            for id in ids { self.recalculate_hbm(id)?; }
        }
        Ok(())
    }
}
