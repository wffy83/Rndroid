// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayDeviceConfig's per-panel XML input and its application to the display owner.

use super::{failure, thermal_throttling_data, BrightnessMap, DisplayDeviceConfig,
    HighBrightnessModeData, Result, ThermalLevel};
use native_file_path_client::FilePath;
use native_framework::{
    native_display_info::RefreshRateRange,
    native_display_manager_internal::RefreshRateLimitation,
    native_log_output::{self, SYSTEM},
    ControlPoints, NativeSpline,
};
use std::{collections::BTreeMap, fs::File, io::BufReader, str::FromStr, sync::Arc};
use xml::reader::{EventReader, XmlEvent};

const TAG: &str = "DisplayDeviceConfig";

pub(super) struct Element {
    name: String,
    attributes: Vec<xml::attribute::OwnedAttribute>,
    text: String,
    children: Vec<Self>,
}

impl Element {
    pub(super) fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().rev().find(|child| child.name == name)
    }

    fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.children.iter().filter(move |child| child.name == name)
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|attr| attr.name.local_name == name).map(|attr| attr.value.as_str())
    }

    pub(super) fn value<T: FromStr>(&self) -> Result<T> {
        self.text.trim().parse().map_err(|_| failure("NumberFormatException",
            format!("Invalid value for {}: {:?}", self.name, self.text)))
    }

    fn required(&self, name: &str) -> Result<&Self> {
        self.child(name).ok_or_else(|| failure("NullPointerException",
            format!("Missing {name} in {}", self.name)))
    }

    fn optional<T: FromStr>(&self, name: &str) -> Result<Option<T>> {
        self.child(name).map(Self::value).transpose()
    }

    fn number<T: FromStr>(&self, name: &str) -> Result<T> {
        self.required(name)?.value()
    }

    fn string(&self, name: &str) -> Option<String> {
        self.child(name).map(|child| child.text.clone())
    }
}

pub(super) fn read(file: &FilePath) -> Option<Element> {
    let path = String::from_utf16_lossy(file.as_utf16());
    match parse(&path) {
        Ok(node) => node,
        Err(error) => {
            native_log_output::error(SYSTEM, TAG,
                &format!("Encountered an error while reading/parsing display config file: {path}: {error}"));
            None
        }
    }
}

fn parse(path: &str) -> Result<Option<Element>> {
    let input = BufReader::new(File::open(path)?);
    let mut stack = Vec::<Element>::new();
    for event in EventReader::new(input) {
        match event? {
            XmlEvent::StartElement { name, attributes, .. } => {
                if stack.is_empty() && name.local_name != "displayConfiguration" { return Ok(None); }
                stack.push(Element { name: name.local_name, attributes,
                    text: String::new(), children: Vec::new() });
            }
            XmlEvent::Characters(text) | XmlEvent::CData(text) | XmlEvent::Whitespace(text) => {
                if let Some(node) = stack.last_mut() { node.text.push_str(&text); }
            }
            XmlEvent::EndElement { .. } => {
                let node = stack.pop().expect("XML reader balances elements");
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    return Ok(Some(node));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

pub(super) fn brightness_map(node: &Element, min: f32, max: f32) -> Result<BrightnessMap> {
    let (nits, backlight): (Vec<f32>, Vec<f32>) = node.children("point")
        .map(|point| Ok((point.number::<f32>("nits")?, point.number::<f32>("value")?)))
        .collect::<Result<Vec<_>>>()?.into_iter().unzip();
    if nits.windows(2).any(|p| p[0] > p[1]) || backlight.windows(2).any(|p| p[0] > p[1]) {
        return Err(failure("IllegalArgumentException", "screenBrightnessMap must be non-decreasing"));
    }
    BrightnessMap::from_points(nits, backlight, min, max, node.attribute("interpolation") == Some("linear"))
}

pub(super) fn squared_diagonal(width: i32, height: i32) -> i32 {
    width.wrapping_mul(width).wrapping_add(height.wrapping_mul(height))
}

pub(super) fn density_mapping(config: &Element) -> Result<Vec<(i32, i32)>> {
    let Some(node) = config.child("densityMapping") else { return Ok(Vec::new()); };
    let mut entries = node.children("density").map(|entry| {
        Ok((squared_diagonal(entry.number("width")?, entry.number("height")?), entry.number("density")?))
    }).collect::<Result<Vec<_>>>()?;
    entries.sort_unstable_by_key(|entry| entry.0);
    if entries.windows(2).any(|p| p[0].0 == p[1].0 || p[0].1 > p[1].1) {
        return Err(failure("IllegalStateException", "Invalid density mapping order"));
    }
    Ok(entries)
}

fn thermal_status(point: &Element) -> Option<i32> {
    match point.child("thermalStatus")?.text.trim() {
        "none" => Some(0), "light" => Some(1), "moderate" => Some(2), "severe" => Some(3),
        "critical" => Some(4), "emergency" => Some(5), "shutdown" => Some(6), _ => None,
    }
}

fn refresh_range(node: &Element) -> Result<RefreshRateRange> {
    Ok(RefreshRateRange::new(node.number("minimum")?, node.number("maximum")?))
}

impl DisplayDeviceConfig {
    pub(super) fn load_file_values(&mut self, xml: &Element) -> Result<()> {
        self.name = xml.string("name");
        self.density_mapping = density_mapping(xml)?;
        self.force_surface_control_brightness = xml.child("quirks").is_some_and(|quirks|
            quirks.children("quirk").any(|quirk| quirk.text.as_str() == "canSetBrightnessViaHwc"));
        if let Some(thermal) = xml.child("thermalThrottling") {
            self.load_thermal(thermal)?;
        }
        if let Some(hbm) = xml.child("highBrightnessMode") {
            self.load_high_brightness(hbm)?;
        }
        self.load_ramps_and_sensors(xml)?;
        if let Some(auto) = xml.child("autoBrightness") {
            self.global.auto_brightness_available &= auto.attribute("enabled") != Some("false");
            self.auto_brightness_debounce_millis = (auto.optional("brighteningLightDebounceMillis")?,
                auto.optional("darkeningLightDebounceMillis")?);
        }
        if let Some(refresh) = xml.child("refreshRate") {
            self.global.default_refresh_rate = refresh.optional("defaultRefreshRate")?
                .unwrap_or(self.global.default_refresh_rate);
            self.global.default_peak_refresh_rate = refresh.optional("defaultPeakRefreshRate")?
                .unwrap_or(self.global.default_peak_refresh_rate);
            self.global.default_refresh_rate_hbm_hdr = refresh.optional("defaultRefreshRateInHbmHdr")?
                .unwrap_or(self.global.default_refresh_rate_hbm_hdr);
            self.global.default_refresh_rate_hbm_sunlight = refresh.optional("defaultRefreshRateInHbmSunlight")?
                .unwrap_or(self.global.default_refresh_rate_hbm_sunlight);
            if let Some(profiles) = refresh.child("refreshRateZoneProfiles") {
                for profile in profiles.children("refreshRateZoneProfile") {
                    if let Some(id) = profile.attribute("id") {
                        self.refresh_rate_zone_profiles.insert(id.encode_utf16().collect(),
                            Arc::new(refresh_range(profile.required("refreshRateRange")?)?));
                    }
                }
            }
        }
        Ok(())
    }

    fn load_ramps_and_sensors(&mut self, xml: &Element) -> Result<()> {
        let global = &mut self.global;
        if let (Some(fast_up), Some(fast_down), Some(slow_up), Some(slow_down)) = (
            xml.optional("screenBrightnessRampFastIncrease")?,
            xml.optional("screenBrightnessRampFastDecrease")?,
            xml.optional("screenBrightnessRampSlowIncrease")?,
            xml.optional("screenBrightnessRampSlowDecrease")?,
        ) {
            (global.ramp_fast_increase, global.ramp_fast_decrease,
                global.ramp_slow_increase, global.ramp_slow_decrease) = (fast_up, fast_down, slow_up, slow_down);
        }
        global.ramp_increase_max_millis = i64::from(xml.optional::<i32>("screenBrightnessRampIncreaseMaxMillis")?.unwrap_or(0));
        global.ramp_decrease_max_millis = i64::from(xml.optional::<i32>("screenBrightnessRampDecreaseMaxMillis")?.unwrap_or(0));
        if let Some(light) = xml.child("lightSensor") {
            global.ambient_sensor_type = light.string("type").unwrap_or_default();
            global.ambient_sensor_name = light.string("name").unwrap_or_default();
        }
        if let Some(proximity) = xml.child("proxSensor") {
            global.proximity_sensor_name = proximity.string("name");
            global.proximity_sensor_type = proximity.string("type");
            if let Some(range) = proximity.child("refreshRate") {
                self.proximity_refresh_rate = refresh_range(range)?;
            }
        }
        self.screen_off_brightness_sensor = xml.child("screenOffBrightnessSensor")
            .map(|sensor| (sensor.string("name"), sensor.string("type")));
        self.screen_off_brightness_sensor_lux = xml.child("screenOffBrightnessSensorValueToLux")
            .map(|values| values.children("item").map(Element::value).collect()).transpose()?;
        self.ambient_horizon_millis.0 = xml.optional("ambientLightHorizonLong")?.unwrap_or(self.ambient_horizon_millis.0);
        self.ambient_horizon_millis.1 = xml.optional("ambientLightHorizonShort")?.unwrap_or(self.ambient_horizon_millis.1);
        for (pair, name) in ["displayBrightnessChangeThresholds", "ambientBrightnessChangeThresholds",
            "displayBrightnessChangeThresholdsIdle", "ambientBrightnessChangeThresholdsIdle"].into_iter().enumerate() {
            let Some(thresholds) = xml.child(name) else { continue; };
            for (index, kind) in ["brighteningThresholds", "darkeningThresholds"].into_iter().enumerate() {
                let Some(values) = thresholds.child(kind) else { continue; };
                let threshold = &mut global.thresholds[pair * 2 + index];
                threshold.minimum = values.optional("minimum")?.unwrap_or(0.0);
                if let Some(points) = values.child("brightnessThresholdPoints") {
                    let (levels, percentages): (Vec<_>, Vec<f32>) = points.children("brightnessThresholdPoint")
                        .map(|point| Ok((point.number::<f32>("threshold")?, point.number::<f32>("percentage")?)))
                        .collect::<Result<Vec<_>>>()?.into_iter().unzip();
                    threshold.levels = Arc::new(levels);
                    threshold.percentages = Arc::new(percentages.into_iter().map(|value| value / 10.0).collect());
                }
            }
        }
        Ok(())
    }

    fn load_thermal(&mut self, config: &Element) -> Result<()> {
        let mut brightness = BTreeMap::new();
        for map in config.children("brightnessThrottlingMap") {
            let id: Vec<u16> = map.attribute("id").unwrap_or("default").encode_utf16().collect();
            let mut levels = Vec::new();
            let mut valid = true;
            for point in map.children("brightnessThrottlingPoint") {
                let Some(status) = thermal_status(point) else { valid = false; break; };
                levels.push(ThermalLevel { status, brightness: point.number("brightness")? });
            }
            if !valid { continue; }
            if brightness.insert(id, thermal_throttling_data(levels)).is_some() {
                return Err(failure("RuntimeException", "Brightness throttling map ID already exists"));
            }
        }
        self.thermal_brightness_map = Arc::new(brightness);
        for map in config.children("refreshRateThrottlingMap") {
            let id: Vec<u16> = map.attribute("id").unwrap_or("default").encode_utf16().collect();
            let mut rates = BTreeMap::new();
            for point in map.children("refreshRateThrottlingPoint") {
                let Some(status) = thermal_status(point) else { continue; };
                if let std::collections::btree_map::Entry::Vacant(entry) = rates.entry(status) {
                    entry.insert(Arc::new(refresh_range(point.required("refreshRateRange")?)?));
                }
            }
            if !rates.is_empty() { self.refresh_rate_throttling_map.entry(id).or_insert(Arc::new(rates)); }
        }
        Ok(())
    }

    fn load_high_brightness(&mut self, hbm: &Element) -> Result<()> {
        let point: f32 = hbm.number("transitionPoint")?;
        if point >= self.global.backlight_maximum {
            return Err(failure("IllegalArgumentException", "HBM transition point is not below the panel maximum"));
        }
        let timing = hbm.required("timing")?;
        let millis = |key| timing.number::<i64>(key).map(|seconds| seconds.wrapping_mul(1000));
        let hdr_pct = hbm.optional::<f32>("minimumHdrPercentOfScreen")?
            .filter(|value| (0.0..=1.0).contains(value)).unwrap_or(0.5);
        let data = HighBrightnessModeData {
            transition_point: self.global.mapping.backlight_to_brightness.interpolate(point),
            minimum_lux: hbm.number("minimumLux")?,
            time_window_millis: millis("timeWindowSecs")?,
            time_max_millis: millis("timeMaxSecs")?,
            time_min_millis: millis("timeMinSecs")?,
            allow_in_low_power: hbm.number("allowInLowPowerMode")?,
            minimum_hdr_percent_of_screen: hdr_pct,
        };
        if matches!(hbm.attribute("enabled"), Some("true" | "1")) {
            self.high_brightness_mode = Some(data);
        }
        if let Some(range) = hbm.child("refreshRate") {
            self.refresh_rate_limitations = Arc::new(vec![RefreshRateLimitation { kind: 1, range: refresh_range(range)? }]);
        }
        if let Some(map) = hbm.child("sdrHdrRatioMap") {
            let (nits, ratios): (Vec<f32>, Vec<f32>) = map.children("point")
                .map(|point| Ok((point.number::<f32>("sdrNits")?, point.number::<f32>("hdrRatio")?)))
                .collect::<Result<Vec<_>>>()?.into_iter().unzip();
            if !nits.is_empty() && !nits.windows(2).any(|pair| pair[0] > pair[1]) {
                self.sdr_to_hdr_ratio = Some(NativeSpline::new(&ControlPoints::new(&nits),
                    &ControlPoints::new(&ratios))?);
            }
        }
        Ok(())
    }
}
