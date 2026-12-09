// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayDeviceConfig source selection and initialization for physical displays.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_brightness_conversion_client::int_to_float;
use native_framework::{ControlPoints, NativeSpline as Spline};
use once_cell::sync::Lazy;
use std::sync::Arc;
use std::collections::BTreeMap;
use native_framework::native_display_info::{RefreshRateRange, ThermalRefreshRates};
use crate::display_service::config_resources as r;
use r::*;
mod selection;
mod config_file;
pub use selection::{select_primary, select_secondary, PrimarySelection};
type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
struct ConfigError { kind: &'static str, message: String }
impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}: {}", self.kind, self.message) }
}
impl std::error::Error for ConfigError {}
pub(in crate::display_service) fn failure(kind: &'static str, message: impl Into<String>) -> Error { Box::new(ConfigError { kind, message: message.into() }) }
pub(in crate::display_service) fn resource(error: native_framework::native_system_resources_client::ResourceReadError) -> Error {
    failure(if error.not_found { "Resources.NotFoundException" } else { "Resources failure" }, error.message)
}
fn integer(resources: &NativeApplicationContext, id: u32) -> Result<i32> {
    resources.context_integer(id).map_err(|e| failure("Resources failure", e))
}
fn floats(resources: &NativeApplicationContext, id: u32) -> Result<Vec<f32>> { resources.context_numeric_float_array(id, -1.0).map_err(resource) }
fn ints(resources: &NativeApplicationContext, id: u32) -> Result<Vec<i32>> { resources.context_int_array(id).map_err(resource) }
fn float(resources: &NativeApplicationContext, id: u32) -> Result<f32> { resources.context_float(id).map_err(resource) }
fn number(value: f32) -> String { native_float_client::to_string(value) }

/// Original create(Context, physicalId, isFirstDisplay), currently the no-file first-display
/// branch. The context is retained just as mContext, not replaced with Resources.getSystem().
pub struct DisplayDeviceConfig {
    _context: NativeApplicationContext,
    pub global: GlobalConfig,
    name: Option<String>,
    force_surface_control_brightness: bool,
    proximity_refresh_rate: RefreshRateRange,
    pub(super) high_brightness_mode: Option<HighBrightnessModeData>,
    sdr_to_hdr_ratio: Option<Spline>,
    density_mapping: Vec<(i32, i32)>,
    pub(super) screen_off_brightness_sensor: Option<(Option<String>, Option<String>)>,
    pub(super) screen_off_brightness_sensor_lux: Option<Vec<i32>>,
    pub(super) ambient_horizon_millis: (i32, i32),
    pub(super) auto_brightness_debounce_millis: (Option<i64>, Option<i64>),
    refresh_rate_zone_profiles: BTreeMap<Vec<u16>, Arc<RefreshRateRange>>,
    refresh_rate_throttling_map: BTreeMap<Vec<u16>, ThermalRefreshRates>,
    thermal_brightness_map: Arc<ThermalThrottlingMap>,
    refresh_rate_limitations: Arc<Vec<native_framework::native_display_manager_internal::RefreshRateLimitation>>,
}
impl DisplayDeviceConfig {
    pub fn create(context: NativeApplicationContext, physical_id: i64, first: bool) -> Result<Self> {
        let selected = match select_primary(physical_id, first)? {
            PrimarySelection::GlobalResources => None,
            PrimarySelection::File(file) => Some(file),
            PrimarySelection::PlatformDefaults => return Err(failure("Unfinished Android path",
                "DisplayDeviceConfig secondary-display static defaults are not connected")),
        };
        let xml = selected.as_ref().and_then(config_file::read);
        let mut global = GlobalConfig::load(&context, xml.as_ref())?;
        if let Some(file) = selected {
            global.loaded_from = String::from_utf16_lossy(file.as_utf16());
        }
        let mut config = Self { _context: context, global, name: None, force_surface_control_brightness: false,
            proximity_refresh_rate: RefreshRateRange::new(0.0, f32::INFINITY),
            high_brightness_mode: None, sdr_to_hdr_ratio: None, density_mapping: Vec::new(),
            screen_off_brightness_sensor: None, screen_off_brightness_sensor_lux: None,
            ambient_horizon_millis: (10_000, 2_000),
            auto_brightness_debounce_millis: (None, None),
            refresh_rate_zone_profiles: BTreeMap::new(),
            refresh_rate_throttling_map: BTreeMap::new(), thermal_brightness_map: Arc::new(BTreeMap::new()),
            refresh_rate_limitations: Arc::new(Vec::new()) };
        if let Some(xml) = &xml {
            config.load_file_values(xml)?;
        }
        if let Some(default) = select_secondary(&config._context)?.as_ref().and_then(config_file::read) {
            if config.density_mapping.is_empty() {
                config.density_mapping = config_file::density_mapping(&default)?;
            }
        }
        Ok(config)
    }
    pub fn force_surface_control_brightness(&self) -> bool { self.force_surface_control_brightness }
    pub fn name(&self) -> Option<&str> { self.name.as_deref() }
    pub fn has_sdr_to_hdr_ratio_spline(&self) -> bool { self.sdr_to_hdr_ratio.is_some() }
    pub(super) fn hdr_brightness_from_sdr(&self, brightness: f32, max_ratio: f32) -> Option<f32> {
        let ratio = self.sdr_to_hdr_ratio.as_ref()?;
        let mapping = &self.global.mapping;
        let nits = self.global.nits_from_backlight(self.global.backlight_from_brightness(brightness));
        if nits == -1.0 { return None; }
        let ratio = ratio.interpolate(nits);
        let ratio = if ratio.is_nan() || max_ratio.is_nan() { f32::NAN } else { ratio.min(max_ratio) };
        let backlight = mapping.nits_to_backlight.as_ref()?.interpolate(nits * ratio)
            .clamp(self.global.backlight_minimum, self.global.backlight_maximum);
        Some(mapping.backlight_to_brightness.interpolate(backlight))
    }
    pub fn thermal_brightness_map(&self) -> Arc<ThermalThrottlingMap> { self.thermal_brightness_map.clone() }
    /// Original SensorData.matches on the selected configuration.
    pub fn proximity_refresh_rate(&self, name: Option<&str>, kind: Option<&str>)
        -> Option<native_framework::native_display_info::RefreshRateRange> {
        let named = name.map_or(false, |value| !value.is_empty());
        let typed = kind.map_or(false, |value| !value.is_empty());
        ((named || typed)
            && (!named || name == self.global.proximity_sensor_name.as_deref())
            && (!typed || kind == self.global.proximity_sensor_type.as_deref()))
            .then(|| self.proximity_refresh_rate.clone())
    }
    /// Original HBM-config list.
    pub fn refresh_rate_limitations(&self)
        -> Arc<Vec<native_framework::native_display_manager_internal::RefreshRateLimitation>> {
        self.refresh_rate_limitations.clone()
    }
    /// Original map lookup.
    pub fn refresh_range(&self, id: Option<&[u16]>) -> Option<Arc<RefreshRateRange>> {
        id.filter(|id| !id.is_empty()).and_then(|id| self.refresh_rate_zone_profiles.get(id)).cloned()
    }
    pub fn thermal_refresh_rates(&self, id: Option<&[u16]>) -> Option<ThermalRefreshRates> {
        let default_id = [100_u16, 101, 102, 97, 117, 108, 116];
        self.refresh_rate_throttling_map.get(id.unwrap_or(&default_id)).cloned()
    }
    pub fn density(&self, width: i32, height: i32, physical_density: f32) -> i32 {
        if self.density_mapping.is_empty() {
            // Java promotes to double for '+ 0.5', after the float multiply; cast truncates.
            return (f64::from(physical_density * 160.0) + 0.5) as i32;
        }
        let diagonal = config_file::squared_diagonal(width, height);
        let next = self.density_mapping.partition_point(|entry| entry.0 <= diagonal);
        let previous = next.checked_sub(1).map_or((0, 0), |i| self.density_mapping[i]);
        if previous.0 == diagonal { return previous.1; }
        let (left, right) = self.density_mapping.get(next).map_or(((0, 0), previous), |&right| (previous, right));
        let (x, x1, x2) = (f64::from(diagonal).sqrt(), f64::from(left.0).sqrt(), f64::from(right.0).sqrt());
        ((x - x1) * f64::from(right.1 - left.1) / (x2 - x1) + f64::from(left.1) + 0.5).floor() as i32
    }
}

#[derive(Clone, Copy)]
pub(super) struct HighBrightnessModeData {
    pub transition_point: f32,
    pub minimum_lux: f32,
    pub time_window_millis: i64,
    pub time_max_millis: i64,
    pub time_min_millis: i64,
    pub allow_in_low_power: bool,
    pub minimum_hdr_percent_of_screen: f32,
}

#[derive(Clone)]
pub struct ThermalLevel { pub status: i32, pub brightness: f32 }
pub type ThermalThrottlingMap = BTreeMap<Vec<u16>, Option<Arc<Vec<ThermalLevel>>>>;
pub fn thermal_throttling_data(levels: Vec<ThermalLevel>) -> Option<Arc<Vec<ThermalLevel>>> {
    let error = |message: String| { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "DisplayDeviceConfig", &message); None };
    if levels.is_empty() { return error("BrightnessThrottlingData received null or empty throttling levels".to_owned()); }
    for pair in levels.windows(2) {
        if pair[1].status <= pair[0].status { return error(format!(
            "brightnessThrottlingMap must be strictly increasing, ignoring configuration. ThermalStatus {} <= {}", pair[1].status, pair[0].status)); }
        if pair[1].brightness >= pair[0].brightness { return error(format!(
            "brightnessThrottlingMap must be strictly decreasing, ignoring configuration. Brightness {} >= {}", number(pair[1].brightness), number(pair[0].brightness))); }
    }
    for level in &levels { if level.brightness > 1.0 { return error(format!(
        "brightnessThrottlingMap contains a brightness value exceeding system max. Brightness {} > 1.0", number(level.brightness))); } }
    Some(Arc::new(levels))
}

pub struct BrightnessMap {
    pub raw_nits: Option<Vec<f32>>, pub raw_backlight: Option<Vec<f32>>,
    /// Same arrays retained by their spline consumers, not duplicate long-lived Vec snapshots.
    pub nits: Option<ControlPoints>, pub backlight: Option<ControlPoints>, pub brightness: Option<ControlPoints>,
    pub brightness_to_backlight: Spline, pub backlight_to_brightness: Spline,
    pub backlight_to_nits: Option<Spline>, pub nits_to_backlight: Option<Spline>,
}
impl BrightnessMap {
    fn load(resources: &NativeApplicationContext, min: f32, max: f32) -> Result<Self> {
        let raw_nits = floats(resources, CONFIG_SCREENBRIGHTNESSNITS)?;
        let raw_backlight: Vec<f32> = ints(resources, CONFIG_SCREENBRIGHTNESSBACKLIGHT)?.into_iter().map(int_to_float).collect();
        Self::from_points(raw_nits, raw_backlight, min, max, false)
    }

    fn from_points(raw_nits: Vec<f32>, raw_backlight: Vec<f32>, min: f32, max: f32, linear: bool) -> Result<Self> {
        if raw_nits.is_empty() || raw_backlight.is_empty() {
            // Both original spline objects share the same one [0,1] array for X and Y.
            let points = ControlPoints::new(&[0.0, 1.0]);
            return Ok(Self { raw_nits: None, raw_backlight: None, nits: None, backlight: None,
                brightness: None, brightness_to_backlight: Spline::new(&points, &points)?,
                backlight_to_brightness: Spline::new(&points, &points)?, backlight_to_nits: None, nits_to_backlight: None });
        }
        if raw_backlight[0] > min || raw_backlight[raw_backlight.len() - 1] < max || min > max {
            return Err(failure("IllegalStateException", format!("Min or max values are invalid; raw min={}; raw max={}; backlight min={}; backlight max={}",
                number(raw_backlight[0]), number(raw_backlight[raw_backlight.len()-1]), number(min), number(max))));
        }
        let value = |values: &[f32], i: usize| values.get(i).copied().ok_or_else(|| failure("ArrayIndexOutOfBoundsException", format!("length={}; index={i}", values.len())));
        let interpolate = |i: usize, backlight: f32| -> Result<f32> {
            let start = value(&raw_backlight, i)?; let stop = value(&raw_backlight, i + 1)?;
            let a = value(&raw_nits, i)?; let b = value(&raw_nits, i + 1)?;
            Ok(a + (b - a) * ((backlight - start) / (stop - start)))
        };
        let start = (0..raw_backlight.len()-1).find(|i| raw_backlight[i+1] > min).unwrap_or(0);
        let (mut backlight, mut nits) = (Vec::new(), Vec::new());
        for i in start..raw_backlight.len() {
            let last = raw_backlight[i] >= max || i >= raw_backlight.len()-1;
            let (b, n) = if i == start {
                // MathUtils.max/min use comparisons, retaining their original NaN selection.
                let b = if raw_backlight[i] > min { raw_backlight[i] } else { min };
                (b, interpolate(i, b)?)
            } else if last {
                let b = if raw_backlight[i] < max { raw_backlight[i] } else { max };
                (b, interpolate(i-1, b)?)
            } else { (raw_backlight[i], value(&raw_nits, i)?) };
            backlight.push(b); nits.push(n); if last { break; }
        }
        let brightness: Vec<f32> = backlight.iter().map(|b| 0.0 + 1.0 * ((b-backlight[0])/(backlight[backlight.len()-1]-backlight[0]))).collect();
        let b = ControlPoints::new(&backlight); let n = ControlPoints::new(&nits); let v = ControlPoints::new(&brightness);
        let spline = if linear { Spline::new_linear } else { Spline::new };
        let brightness_to_backlight = spline(&v, &b)?;
        let backlight_to_brightness = spline(&b, &v)?;
        let backlight_to_nits = Some(spline(&b, &n)?);
        let nits_to_backlight = Some(spline(&n, &b)?);
        Ok(Self { raw_nits: Some(raw_nits), raw_backlight: Some(raw_backlight), nits: Some(n), backlight: Some(b),
            brightness: Some(v), brightness_to_backlight, backlight_to_brightness, backlight_to_nits, nits_to_backlight })
    }
}
// Original class-static defaults are shared across active/idle fields and config instances.
static SCREEN_LEVELS: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![0.0]));
static AMBIENT_LEVELS: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![0.0]));
static SCREEN_BRIGHT: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![100.0]));
static SCREEN_DARK: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![200.0]));
static AMBIENT_BRIGHT: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![100.0]));
static AMBIENT_DARK: Lazy<Arc<Vec<f32>>> = Lazy::new(|| Arc::new(vec![200.0]));
pub struct Threshold { pub levels: Arc<Vec<f32>>, pub percentages: Arc<Vec<f32>>, pub minimum: f32 }
fn threshold(resources: &NativeApplicationContext, screen: bool, bright: bool) -> Result<Threshold> {
    let level_id = if screen { CONFIG_SCREENTHRESHOLDLEVELS } else { CONFIG_AMBIENTTHRESHOLDLEVELS };
    let percentage_id = match (screen, bright) {
        (true,true) => CONFIG_SCREENBRIGHTENINGTHRESHOLDS, (true,false) => CONFIG_SCREENDARKENINGTHRESHOLDS,
        (false,true) => CONFIG_AMBIENTBRIGHTENINGTHRESHOLDS, (false,false) => CONFIG_AMBIENTDARKENINGTHRESHOLDS,
    };
    let levels = ints(resources, level_id)?; let permille = ints(resources, percentage_id)?;
    if levels.is_empty() && permille.is_empty() {
        return Ok(Threshold { levels: if screen { SCREEN_LEVELS.clone() } else { AMBIENT_LEVELS.clone() },
            percentages: match (screen, bright) { (true,true) => SCREEN_BRIGHT.clone(), (true,false) => SCREEN_DARK.clone(),
                (false,true) => AMBIENT_BRIGHT.clone(), (false,false) => AMBIENT_DARK.clone() }, minimum: 0.0 });
    }
    if permille.len() != levels.len()+1 { return Err(failure("IllegalArgumentException", "Brightness threshold arrays do not align in length")); }
    let mut levels: Vec<f32> = std::iter::once(0.0).chain(levels.into_iter().map(|v| v as f32)).collect();
    if screen && levels.iter().any(|v| *v < 0.0 || *v > 1.0) {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "DisplayDeviceConfig", "Detected screen thresholdLevels on a deprecated brightness scale");
        for level in &mut levels { *level /= 255.0; }
    }
    Ok(Threshold { levels: Arc::new(levels), percentages: Arc::new(permille.into_iter().map(|v| v as f32/10.0).collect()), minimum: 0.0 })
}
pub struct BlockingZone { pub refresh_rate: i32, pub display: Arc<Vec<i32>>, pub ambient: Arc<Vec<i32>> }
fn blocking(resources: &NativeApplicationContext, high: bool) -> Result<BlockingZone> {
    let (rate, display, ambient) = if high {
        (CONFIG_FIXEDREFRESHRATEINHIGHZONE, CONFIG_HIGHDISPLAYBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE, CONFIG_HIGHAMBIENTBRIGHTNESSTHRESHOLDSOFFIXEDREFRESHRATE)
    } else { (CONFIG_DEFAULTREFRESHRATEINZONE, CONFIG_BRIGHTNESSTHRESHOLDSOFPEAKREFRESHRATE, CONFIG_AMBIENTTHRESHOLDSOFPEAKREFRESHRATE) };
    let refresh_rate = integer(resources, rate)?; let display = ints(resources, display)?; let ambient = ints(resources, ambient)?;
    if display.len() != ambient.len() {
        let (zone, title) = if high { ("high", "High") } else { ("low", "Low") };
        return Err(failure("RuntimeException", format!("display {zone} brightness threshold array and ambient brightness threshold array have different length: m{title}DisplayBrightnessThresholds={display:?}, m{title}AmbientBrightnessThresholds={ambient:?}")));
    }
    Ok(BlockingZone { refresh_rate, display: Arc::new(display), ambient: Arc::new(ambient) })
}
pub struct GlobalConfig {
    pub brightness_default: f32, pub backlight_minimum: f32, pub backlight_maximum: f32,
    pub mapping: BrightnessMap, pub ramp_fast_increase: f32, pub ramp_slow_increase: f32,
    pub ramp_fast_decrease: f32, pub ramp_slow_decrease: f32,
    pub ramp_decrease_max_millis: i64, pub ramp_increase_max_millis: i64,
    pub ambient_sensor_type: String, pub ambient_sensor_name: String,
    pub proximity_sensor_type: Option<String>, pub proximity_sensor_name: Option<String>,
    /// Original screen bright/dark, ambient bright/dark, then the same four idle reads.
    pub thresholds: Vec<Threshold>, pub brightness_levels_nits: Vec<f32>, pub brightness_levels_lux: Vec<f32>,
    pub auto_brightness_available: bool, pub default_peak_refresh_rate: i32, pub default_refresh_rate: i32,
    pub default_refresh_rate_hbm_hdr: i32, pub default_refresh_rate_hbm_sunlight: i32,
    pub lower_zone: BlockingZone, pub higher_zone: BlockingZone, pub loaded_from: String,
}
impl GlobalConfig {
    pub fn backlight_from_brightness(&self, brightness: f32) -> f32 {
        self.mapping.brightness_to_backlight.interpolate(brightness)
    }
    pub fn nits_from_backlight(&self, backlight: f32) -> f32 {
        let Some(spline) = &self.mapping.backlight_to_nits else { return -1.0; };
        // Original Math.max, including NaN and signed-zero behavior (not Rust f32::max).
        let minimum = self.backlight_minimum;
        let value = if backlight.is_nan() { backlight }
            else if backlight == 0.0 && minimum == 0.0 && backlight.to_bits() == 0x80000000 { minimum }
            else if backlight >= minimum { backlight } else { minimum };
        spline.interpolate(value)
    }
    /// Original initFromGlobalXml order, on the caller's actual overlay Context ResourcesImpl.
    fn load(resources: &NativeApplicationContext, xml: Option<&config_file::Element>) -> Result<Self> {
        let brightness_default = if let Some(value) =
            xml.and_then(|xml| xml.child("screenBrightnessDefault")).map(config_file::Element::value).transpose()? {
            value
        } else {
            let value = float(resources, CONFIG_SCREENBRIGHTNESSSETTINGDEFAULTFLOAT)?;
            if value == -2.0 { int_to_float(integer(resources, CONFIG_SCREENBRIGHTNESSSETTINGDEFAULT)?) } else { value }
        };
        let min = float(resources, CONFIG_SCREENBRIGHTNESSSETTINGMINIMUMFLOAT)?;
        let max = float(resources, CONFIG_SCREENBRIGHTNESSSETTINGMAXIMUMFLOAT)?;
        let (backlight_minimum, backlight_maximum) = if min == -2.0 || max == -2.0 {
            (int_to_float(integer(resources, CONFIG_SCREENBRIGHTNESSSETTINGMINIMUM)?), int_to_float(integer(resources, CONFIG_SCREENBRIGHTNESSSETTINGMAXIMUM)?))
        } else { (min,max) };
        let mapping = match xml.and_then(|xml| xml.child("screenBrightnessMap")) {
            Some(map) => config_file::brightness_map(map, backlight_minimum, backlight_maximum)?,
            None => BrightnessMap::load(resources, backlight_minimum, backlight_maximum)?,
        };
        let ramp_fast_increase = int_to_float(integer(resources, CONFIG_BRIGHTNESS_RAMP_RATE_FAST)?);
        let ramp_slow_increase = int_to_float(integer(resources, CONFIG_BRIGHTNESS_RAMP_RATE_SLOW)?);
        let ambient_sensor_type = resources.context_string_classified(CONFIG_DISPLAYLIGHTSENSORTYPE).map_err(resource)?;
        let mut thresholds = Vec::with_capacity(8);
        for _idle in [false,true] { for screen in [true,false] { for bright in [true,false] { thresholds.push(threshold(resources,screen,bright)?); } } }
        let brightness_levels_nits = floats(resources, CONFIG_AUTOBRIGHTNESSDISPLAYVALUESNITS)?;
        let brightness_levels_lux = std::iter::once(0.0).chain(ints(resources, CONFIG_AUTOBRIGHTNESSLEVELS)?.into_iter().map(|v| v as f32)).collect();
        let auto_brightness_available = resources.context_boolean_classified(CONFIG_AUTOMATIC_BRIGHTNESS_AVAILABLE).map_err(resource)?;
        let default_peak_refresh_rate = integer(resources, CONFIG_DEFAULTPEAKREFRESHRATE)?;
        let default_refresh_rate = integer(resources, CONFIG_DEFAULTREFRESHRATE)?;
        let default_refresh_rate_hbm_hdr = integer(resources, CONFIG_DEFAULTREFRESHRATEINHBMHDR)?;
        let default_refresh_rate_hbm_sunlight = integer(resources, CONFIG_DEFAULTREFRESHRATEINHBMSUNLIGHT)?;
        let lower_zone = blocking(resources,false)?; let higher_zone = blocking(resources,true)?;
        Ok(Self { brightness_default, backlight_minimum, backlight_maximum, mapping,
            ramp_fast_increase, ramp_slow_increase, ramp_fast_decrease: ramp_fast_increase, ramp_slow_decrease: ramp_slow_increase,
            ramp_decrease_max_millis: 0, ramp_increase_max_millis: 0,
            ambient_sensor_type, ambient_sensor_name: String::new(), proximity_sensor_type: None, proximity_sensor_name: None,
            thresholds, brightness_levels_nits, brightness_levels_lux, auto_brightness_available,
            default_peak_refresh_rate, default_refresh_rate, default_refresh_rate_hbm_hdr, default_refresh_rate_hbm_sunlight,
            lower_zone, higher_zone, loaded_from: "<config.xml>".into() })
    }
}
