// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/RampAnimator.java
// Copyright (C) 2012 The Android Open Source Project

//! Original DMS RampAnimator/DualRampAnimator, not a Framework animation owner substitute.
//! The first/immediate and unchanged-target paths require no frame callback registration.
#![allow(dead_code)]
use crate::display_service::{display_power_state::DisplayPowerState, display_device_config::{Result, failure}};
use native_framework::native_choreographer_client::Choreographer;
use std::sync::Arc;

// Keep the original BrightnessUtils HLG literals (rounded to f32), including C's spelling.
const A: f32 = 0.17883277;
const B: f32 = 0.28466892;
#[allow(clippy::excessive_precision)]
const C: f32 = 0.55991073;
// MathUtils promotes the float argument to Math's double libm entry, then narrows the result.
// AOSP Math.c directly uses bionic log/exp/sqrt; do not replace these with logf/expf/sqrtf.
fn linear_to_gamma(value: f32) -> f32 {
    let normalized = value * 12.0;
    if normalized <= 1.0 { (f64::from(normalized).sqrt() as f32) * 0.5 }
    else { A * (f64::from(normalized - B).ln() as f32) + C }
}
fn gamma_to_linear(value: f32) -> f32 {
    let ret = if value <= 0.5 { let scaled = value / 0.5; scaled * scaled }
        else { (f64::from((value - C) / A).exp() as f32) + B };
    ret.clamp(0.0, 12.0) / 12.0
}
struct RampAnimator {
    object: Arc<DisplayPowerState>, sdr: bool,
    current: f32, target: f32, rate: f32, increase_max_secs: f32, decrease_max_secs: f32,
    first: bool, animating: bool,
}
impl RampAnimator {
    fn new(object: Arc<DisplayPowerState>, sdr: bool) -> Self {
        Self { object, sdr, current: 0.0, target: 0.0, rate: 0.0,
            increase_max_secs: 0.0, decrease_max_secs: 0.0, first: true, animating: false }
    }
    fn set_limits(&mut self, increase: i64, decrease: i64) {
        self.increase_max_secs = if increase > 0 { increase as f32 / 1000.0 } else { 0.0 };
        self.decrease_max_secs = if decrease > 0 { decrease as f32 / 1000.0 } else { 0.0 };
    }
    fn set_target(&mut self, target_linear: f32, mut rate: f32) -> Result<bool> {
        let target = linear_to_gamma(target_linear);
        if self.first || rate <= 0.0 {
            if self.first || target != self.current {
                self.first = false; self.rate = 0.0; self.target = target; self.current = target;
                self.object.set_brightness(gamma_to_linear(target), self.sdr)?;
                self.animating = false;
                return Ok(true);
            }
            return Ok(false);
        }
        if target > self.current && self.increase_max_secs > 0.0
            && (target - self.current) / rate > self.increase_max_secs {
            rate = (target - self.current) / self.increase_max_secs;
        } else if target < self.current && self.decrease_max_secs > 0.0
            && (self.current - target) / rate > self.decrease_max_secs {
            rate = (self.current - target) / self.decrease_max_secs;
        }
        if !self.animating || rate > self.rate || (target <= self.current && self.current <= self.target)
            || (self.target <= self.current && self.current <= target) { self.rate = rate; }
        let changed = self.target != target;
        self.target = target;
        if !self.animating && target != self.current {
            return Err(failure("Unfinished Android path", "RampAnimator timed frame progression requires shared Choreographer callbacks"));
        }
        Ok(changed)
    }
}
pub(in crate::display_service) struct DualRampAnimator {
    _choreographer: Choreographer, first: RampAnimator, second: RampAnimator,
    listener: Option<Arc<dyn Fn() -> Result<()> + Send + Sync>>, awaiting_callback: bool,
}
impl DualRampAnimator {
    pub(in crate::display_service) fn new(object: Arc<DisplayPowerState>) -> Result<Self> {
        let choreographer = Choreographer::get_instance()?;
        Ok(Self { _choreographer: choreographer, first: RampAnimator::new(object.clone(), false),
            second: RampAnimator::new(object, true), listener: None, awaiting_callback: false })
    }
    pub(in crate::display_service) fn set_limits(&mut self, increase: i64, decrease: i64) {
        self.first.set_limits(increase, decrease); self.second.set_limits(increase, decrease);
    }
    pub(in crate::display_service) fn set_listener(&mut self, listener: Arc<dyn Fn() -> Result<()> + Send + Sync>) { self.listener = Some(listener); }
    pub(in crate::display_service) fn animate_to(&mut self, first: f32, second: f32, rate: f32) -> Result<bool> {
        let mut changed = self.first.set_target(first, rate)?;
        changed |= self.second.set_target(second, rate)?; // Do not short-circuit the second property.
        if self.is_animating() != self.awaiting_callback {
            return Err(failure("Unfinished Android path", "DualRampAnimator frame callback registration/removal"));
        }
        Ok(changed)
    }
    pub(in crate::display_service) fn is_animating(&self) -> bool { self.first.animating || self.second.animating }
}
