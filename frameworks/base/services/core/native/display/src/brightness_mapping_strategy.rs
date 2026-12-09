// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/BrightnessMappingStrategy.java
// Copyright (C) 2017 The Android Open Source Project

//! BrightnessMappingStrategy selection and the default physical and simple curves.
#![allow(missing_docs)]
use crate::display_service::{config_resources as r, display_device_config::{DisplayDeviceConfig, Result, resource}};
use native_framework::{ControlPoints, NativeSpline};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_brightness_conversion_client::int_to_float;

pub(super) struct BrightnessMapping {
    lux: ControlPoints,
    default_values: Vec<f32>,
    curve: NativeSpline,
    physical: Option<(NativeSpline, NativeSpline)>,
    max_gamma: f32,
}

impl BrightnessMapping {
    fn new(lux: &[f32], values: Vec<f32>, max_gamma: f32,
        physical: Option<(NativeSpline, NativeSpline)>) -> Result<Self> {
        let lux = ControlPoints::new(lux);
        let curve = Self::curve(&lux, &values, max_gamma, 0.0, physical.as_ref())?;
        Ok(Self { lux, default_values: values, curve, physical, max_gamma })
    }

    fn curve(lux: &ControlPoints, values: &[f32], max_gamma: f32, adjustment: f32,
        physical: Option<&(NativeSpline, NativeSpline)>) -> Result<NativeSpline> {
        let gamma = max_gamma.powf(-adjustment.clamp(-1.0, 1.0));
        let values = values.iter().copied().map(|raw| {
            let value = physical.map_or(raw, |(to_brightness, _)| to_brightness.interpolate(raw));
            let value = if gamma == 1.0 { value } else { value.powf(gamma) };
            physical.map_or(value, |(_, to_nits)| to_nits.interpolate(value))
        }).collect::<Vec<_>>();
        Ok(NativeSpline::new(lux, &ControlPoints::new(&values))?)
    }

    pub(super) fn set_adjustment(&mut self, adjustment: f32) -> Result<()> {
        self.curve = Self::curve(&self.lux, &self.default_values, self.max_gamma,
            adjustment, self.physical.as_ref())?;
        Ok(())
    }

    pub(super) fn brightness(&self, lux: f32) -> f32 {
        let value = self.curve.interpolate(lux);
        self.physical.as_ref().map_or(value, |(to_brightness, _)| to_brightness.interpolate(value))
    }

    pub(super) fn update_nits(&mut self, nits: &ControlPoints, brightness: &ControlPoints,
        adjustment: f32) -> Result<()> {
        if self.physical.is_none() { return Ok(()); }
        let physical = (NativeSpline::new(nits, brightness)?, NativeSpline::new(brightness, nits)?);
        self.curve = Self::curve(&self.lux, &self.default_values, self.max_gamma,
            adjustment, Some(&physical))?;
        self.physical = Some(physical);
        Ok(())
    }

    pub(super) fn adjusted_nits(&self, brightness: f32) -> f32 {
        self.physical.as_ref().map_or(-1.0, |(_, to_nits)| to_nits.interpolate(brightness))
    }
}

pub(super) fn create(context: &NativeApplicationContext, config: &DisplayDeviceConfig, idle: bool)
    -> Result<Option<BrightnessMapping>> {
    let (nits, lux) = if idle {
        let nits = context.context_numeric_float_array(r::CONFIG_AUTOBRIGHTNESSDISPLAYVALUESNITSIDLE, -1.0).map_err(resource)?;
        let lux = std::iter::once(0.0).chain(context.context_int_array(r::CONFIG_AUTOBRIGHTNESSLEVELSIDLE)
            .map_err(resource)?.into_iter().map(|v| v as f32)).collect();
        (nits, lux)
    } else { (config.global.brightness_levels_nits.clone(), config.global.brightness_levels_lux.clone()) };
    let backlight = context.context_int_array(r::CONFIG_AUTOBRIGHTNESSLCDBACKLIGHTVALUES).map_err(resource)?;
    // These resource reads precede mapping validity, even if every curve is empty.
    let max_gamma = context.context_fraction(r::CONFIG_AUTOBRIGHTNESSADJUSTMENTMAXGAMMA, 1, 1)?;
    let _timeout = context.context_integer_classified(r::CONFIG_AUTOBRIGHTNESSSHORTTERMMODELTIMEOUT).map_err(resource)?;
    let mapping = &config.global.mapping;
    if let (Some(screen_nits), Some(screen_brightness)) = (&mapping.nits, &mapping.brightness) {
        if valid(Some(screen_nits.as_slice()), Some(screen_brightness.as_slice())) &&
            valid(Some(&lux), Some(&nits)) {
            let physical = (NativeSpline::new(screen_nits, screen_brightness)?,
                NativeSpline::new(screen_brightness, screen_nits)?);
            return Ok(Some(BrightnessMapping::new(&lux, nits, max_gamma, Some(physical))?));
        }
    }
    if valid_int(&lux, &backlight) && !idle {
        let values = backlight.into_iter().map(int_to_float).collect();
        return Ok(Some(BrightnessMapping::new(&lux, values, max_gamma, None)?));
    }
    Ok(None)
}
fn valid(x: Option<&[f32]>, y: Option<&[f32]>) -> bool {
    let (Some(x), Some(y)) = (x, y) else { return false; };
    if x.is_empty() || y.is_empty() || x.len() != y.len() { return false; }
    if x[0] < 0.0 || y[0] < 0.0 || x[0].is_nan() || y[0].is_nan() { return false; }
    (1..x.len()).all(|i| !(x[i-1] >= x[i] || y[i-1] > y[i] || x[i].is_nan() || y[i].is_nan()))
}
fn valid_int(x: &[f32], y: &[i32]) -> bool {
    if x.is_empty() || y.is_empty() || x.len() != y.len() { return false; }
    if x[0] < 0.0 || y[0] < 0 || x[0].is_nan() { return false; }
    (1..x.len()).all(|i| !(x[i-1] >= x[i] || y[i-1] > y[i] || x[i].is_nan()))
}
