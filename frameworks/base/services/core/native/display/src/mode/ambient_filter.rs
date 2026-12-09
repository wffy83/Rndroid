// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original display.utils WeightedMovingAverageAmbientFilter/RollingBuffer selected only
//! after SensorUtils actually finds a light sensor. This is per-observer filter state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use std::collections::VecDeque;
pub(super) struct AmbientFilter {
    horizon: i32,
    intercept: f32,
    values: VecDeque<(i64, f32)>,
}
impl AmbientFilter {
    pub(super) fn new(context: &NativeApplicationContext) -> Result<Self> {
        let horizon = context.context_integer(r::CONFIG_DISPLAYWHITEBALANCEBRIGHTNESSFILTERHORIZON)?;
        let intercept = context.context_typed_float_or_nan(r::CONFIG_DISPLAYWHITEBALANCEBRIGHTNESSFILTERINTERCEPT)
            .map_err(resource)?;
        let message = if intercept.is_nan() {
            Some("missing configurations: expected config_displayWhiteBalanceBrightnessFilterIntercept")
        } else if horizon <= 0 { Some("horizon must be positive") }
        else if intercept < 0.0 { Some("intercept must be a non-negative number") }
        else { None };
        if let Some(message) = message {
            return Err(Box::new(native_framework::native_throwable_sdk::illegal_argument_message(Some(
                &message.to_utf16_vec()))));
        }
        Ok(Self { horizon, intercept, values: VecDeque::with_capacity(50) })
    }
    fn truncate(&mut self, time: i64) {
        let minimum = time.wrapping_sub(i64::from(self.horizon));
        if self.values.front().map_or(true, |entry| entry.0 >= minimum) { return; }
        // Keep the last old value at minTime: it applied until the next sample.
        while self.values.len() > 1 && self.values.get(1).expect("second sample").0 <= minimum {
            self.values.pop_front();
        }
        self.values.front_mut().expect("nonempty filter").0 = minimum;
    }
    pub(super) fn clear(&mut self) { self.values.clear(); }
    pub(super) fn add(&mut self, time: i64, value: f32) {
        if value < 0.0 { return; }
        self.truncate(time);
        self.values.push_back((time, value));
    }
    fn antiderivative(&self, x: f32) -> f32 { 0.5 * x * x + self.intercept * x }
    pub(super) fn estimate(&mut self, time: i64) -> f32 {
        self.truncate(time);
        let Some(first) = self.values.front() else { return -1.0; };
        let start = first.0;
        let mut previous = 0.0;
        let mut total = 0.0;
        let mut weight_sum = 0.0;
        for (index, (_, value)) in self.values.iter().enumerate() {
            let end = self.values.get(index + 1).map_or_else(|| time.wrapping_add(100), |entry| entry.0);
            let current = end.wrapping_sub(start) as f32 / 1000.0;
            let weight = self.antiderivative(current) - self.antiderivative(previous);
            total += weight * value;
            weight_sum += weight;
            previous = current;
        }
        if weight_sum == 0.0 { self.values.back().expect("nonempty filter").1 }
        else { total / weight_sum }
    }
}
