// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TemperatureWatcher on the same android.bg Handler. It polls only after an
//! actual getForecast call, retains the original mSamples monitor and stops after inactivity.
use super::*;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken};
use native_framework::native_array_map::ArrayMap;

#[derive(Clone, Copy)]
struct Sample { time: i64, temperature: f32 }
pub(super) struct WatcherState {
    last_forecast: i64,
    samples: ArrayMap<Vec<u16>, Vec<Sample>>,
}
impl Default for WatcherState {
    fn default() -> Self { Self { last_forecast: 0, samples: ArrayMap::new() } }
}
struct Update { owner: Arc<ThermalManagerService>, token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for Update {
    fn identity(&self) -> CallbackToken { self.token }
    // The desugared method-reference class metadata has not been supplied; do not invent
    // a Java class name from this Rust wrapper or from its Runnable interface.
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.owner.update_temperature().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
    }
}
impl ThermalManagerService {
    fn update_temperature(self: &Arc<Self>) -> binder::Result<()> {
        let _monitor = self.watcher_monitor.enter();
        let elapsed = native_framework::native_system_clock_client::elapsed_realtime();
        if elapsed.wrapping_sub(lock(&self.watcher).last_forecast) < 10_000 {
            let callback = Arc::new(Update { owner: self.clone(), token: CallbackToken::new() });
            // Consume one same public Handler reference. The callback is resident SS code,
            // retains its original enclosing owner and uses Message.obtain/mark/recycle.
            // Original Handler.postDelayed false is ignored, never executed inline.
            let _ = unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
                self._temperature_watcher_handler.clone().into_owned_native_handle(), Some(callback), 1000) }
                .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)?;
        } else {
            lock(&self.watcher).samples.clear();
            return Ok(());
        }
        let now = native_framework::native_system_clock_client::elapsed_realtime();
        for temperature in self.hal.temperatures(Some(3))? {
            if temperature.value().is_nan() { continue; }
            let mut state = lock(&self.watcher);
            if state.samples.get(temperature.name()).is_none() {
                state.samples.insert(temperature.name().to_vec(), Vec::with_capacity(30));
            }
            let samples = state.samples.get_mut(temperature.name()).expect("same sample name");
            if samples.len() == 30 { samples.remove(0); }
            samples.push(Sample { time: now, temperature: temperature.value() });
        }
        Ok(())
    }
    pub(super) fn forecast(self: &Arc<Self>, seconds: i32) -> binder::Result<f32> {
        if !self.hal_ready.load(Ordering::SeqCst) || !(0..=60).contains(&seconds) { return Ok(f32::NAN); }
        let _monitor = self.watcher_monitor.enter();
        lock(&self.watcher).last_forecast = native_framework::native_system_clock_client::elapsed_realtime();
        if lock(&self.watcher).samples.is_empty() { self.update_temperature()?; }
        let state = lock(&self.watcher);
        if state.samples.is_empty() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "ThermalManagerService", "No temperature samples found");
            return Ok(f32::NAN);
        }
        let thresholds = lock(&self.severe_thresholds);
        if thresholds.is_empty() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "ThermalManagerService", "No temperature thresholds found");
            return Ok(f32::NAN);
        }
        let mut maximum = f32::NAN;
        for (name, samples) in state.samples.iter() {
            let Some(threshold) = thresholds.get(name) else {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "ThermalManagerService", &format!("No threshold found for {}", String::from_utf16_lossy(name)));
                continue;
            };
            // Original getForecast uses samples.get(0), not the most recent item.
            let mut temperature = samples[0].temperature;
            if samples.len() >= 3 { temperature += slope(samples) * seconds as f32 * 1000.0; }
            let zero = *threshold - 30.0;
            let value = if temperature <= zero { 0.0 } else { (temperature - zero) / 30.0 };
            if maximum.is_nan() || value > maximum { maximum = value; }
        }
        Ok(maximum)
    }
}
fn slope(samples: &[Sample]) -> f32 {
    let mut sum_times = 0i64;
    let mut sum_temperatures = 0.0f32;
    for sample in samples {
        sum_times = sum_times.wrapping_add(sample.time);
        sum_temperatures += sample.temperature;
    }
    let mean_time = sum_times / samples.len() as i64;
    let mean_temperature = sum_temperatures / samples.len() as f32;
    let mut variance = 0i64;
    let mut covariance = 0.0f32;
    for sample in samples {
        let time = sample.time.wrapping_sub(mean_time);
        variance = variance.wrapping_add(time.wrapping_mul(time));
        covariance += time as f32 * (sample.temperature - mean_temperature);
    }
    covariance / variance as f32
}
