// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VibratorInfo / Builder / FrequencyProfile construction, not HAL or service policy.
//! No process singleton/cache is introduced; immutable profile references preserve builder sharing.
#![allow(missing_docs)]
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
#[path = "info_lease.rs"]
mod lease;
pub use lease::InfoLease;

#[derive(Clone, Debug)]
pub struct FrequencyProfile {
    resonant_hz: f32,
    minimum_hz: f32,
    resolution_hz: f32,
    max_amplitudes: Vec<f32>,
    range_hz: Option<(f32, f32)>,
}
impl FrequencyProfile {
    pub fn new(resonant_hz: f32, minimum_hz: f32, resolution_hz: f32, amplitudes: Option<&[f32]>) -> Self {
        let max_amplitudes = amplitudes.unwrap_or(&[]).to_vec();
        // Keep the original >0/NaN predicates, not a stronger finite-only validation.
        let mut valid = !resonant_hz.is_nan() && resonant_hz > 0.0
            && !minimum_hz.is_nan() && minimum_hz > 0.0
            && !resolution_hz.is_nan() && resolution_hz > 0.0 && !max_amplitudes.is_empty();
        for &amplitude in &max_amplitudes { valid &= (0.0..=1.0).contains(&amplitude); }
        let maximum_hz = if valid { minimum_hz + resolution_hz * (max_amplitudes.len() - 1) as f32 }
            else { f32::NAN };
        valid &= !maximum_hz.is_nan() && resonant_hz >= minimum_hz
            && resonant_hz <= maximum_hz && minimum_hz < maximum_hz;
        Self { resonant_hz, minimum_hz, resolution_hz, max_amplitudes,
            range_hz: if valid { Some((minimum_hz, maximum_hz)) } else { None } }
    }
    pub fn is_empty(&self) -> bool { self.range_hz.is_none() }
    pub fn range_hz(&self) -> Option<(f32, f32)> { self.range_hz }
    pub fn resonant_hz(&self) -> f32 { self.resonant_hz }
    pub fn minimum_hz(&self) -> f32 { self.minimum_hz }
    pub fn resolution_hz(&self) -> f32 { self.resolution_hz }
    pub fn max_amplitudes(&self) -> &[f32] { &self.max_amplitudes }
}

#[derive(Clone, Debug)]
pub struct VibratorInfo {
    id: i32,
    capabilities: i64,
    supported_effects: Option<BTreeSet<i32>>,
    supported_braking: Option<BTreeSet<i32>>,
    supported_primitives: BTreeMap<i32, i32>,
    primitive_delay_max: i32,
    composition_size_max: i32,
    pwle_primitive_duration_max: i32,
    pwle_size_max: i32,
    q_factor: f32,
    frequency_profile: Arc<FrequencyProfile>,
}
impl VibratorInfo {
    pub fn id(&self) -> i32 { self.id }
    pub fn capabilities(&self) -> i64 { self.capabilities }
    pub fn has_capability(&self, mask: i64) -> bool { (self.capabilities & mask) == mask }
    pub fn supported_effects(&self) -> Option<&BTreeSet<i32>> { self.supported_effects.as_ref() }
    pub fn supported_braking(&self) -> Option<&BTreeSet<i32>> { self.supported_braking.as_ref() }
    pub fn supported_primitives(&self) -> &BTreeMap<i32, i32> { &self.supported_primitives }
    pub fn primitive_delay_max(&self) -> i32 { self.primitive_delay_max }
    pub fn composition_size_max(&self) -> i32 { self.composition_size_max }
    pub fn pwle_primitive_duration_max(&self) -> i32 { self.pwle_primitive_duration_max }
    pub fn pwle_size_max(&self) -> i32 { self.pwle_size_max }
    pub fn q_factor(&self) -> f32 { self.q_factor }
    pub fn frequency_profile(&self) -> &FrequencyProfile { &self.frequency_profile }
}

/// The original mutable builder. Repeated build calls copy sparse values but retain the same
/// immutable FrequencyProfile, exactly as VibratorInfo's constructor does.
pub struct Builder { value: VibratorInfo }
impl Builder {
    pub fn new(id: i32) -> Self {
        Self { value: VibratorInfo { id, capabilities: 0, supported_effects: None,
            supported_braking: None, supported_primitives: BTreeMap::new(), primitive_delay_max: 0,
            composition_size_max: 0, pwle_primitive_duration_max: 0, pwle_size_max: 0, q_factor: f32::NAN,
            frequency_profile: Arc::new(FrequencyProfile::new(f32::NAN, f32::NAN, f32::NAN, None)) } }
    }
    pub fn set_capabilities(&mut self, value: i64) { self.value.capabilities = value; }
    pub fn set_supported_effects(&mut self, value: Option<&[i32]>) {
        self.value.supported_effects = value.map(|values| values.iter().copied().collect());
    }
    pub fn set_supported_braking(&mut self, value: Option<&[i32]>) {
        self.value.supported_braking = value.map(|values| values.iter().copied().collect());
    }
    pub fn set_supported_primitive(&mut self, id: i32, duration: i32) { self.value.supported_primitives.insert(id, duration); }
    pub fn set_primitive_delay_max(&mut self, value: i32) { self.value.primitive_delay_max = value; }
    pub fn set_composition_size_max(&mut self, value: i32) { self.value.composition_size_max = value; }
    pub fn set_pwle_primitive_duration_max(&mut self, value: i32) { self.value.pwle_primitive_duration_max = value; }
    pub fn set_pwle_size_max(&mut self, value: i32) { self.value.pwle_size_max = value; }
    pub fn set_q_factor(&mut self, value: f32) { self.value.q_factor = value; }
    pub fn set_frequency_profile(&mut self, value: Arc<FrequencyProfile>) { self.value.frequency_profile = value; }
    pub fn build(&self) -> VibratorInfo { self.value.clone() }
}
