// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemVibrator's NoVibratorInfo/MultiVibratorInfo construction. These are per-instance
//! immutable Framework values, not a second hardware cache or an NMS capability substitute.
use crate::native_vibrator_info::{Builder, FrequencyProfile, InfoLease, VibratorInfo};
use std::sync::Arc;

pub(super) fn no_vibrator() -> InfoLease {
    let mut value = Builder::new(-1);
    value.set_supported_effects(Some(&[]));
    value.set_supported_braking(Some(&[]));
    InfoLease::new(Arc::new(value.build()))
}
pub(super) fn empty() -> InfoLease { InfoLease::new(Arc::new(Builder::new(-1).build())) }

fn float_property(infos: &[VibratorInfo], get: impl Fn(&VibratorInfo) -> f32) -> f32 {
    let first = get(&infos[0]);
    if first.is_nan() || infos[1..].iter().any(|info| get(info).to_bits() != first.to_bits()) {
        f32::NAN
    } else { first }
}
fn integer_limit(infos: &[VibratorInfo], get: impl Fn(&VibratorInfo) -> i32) -> i32 {
    let mut limit = 0;
    for info in infos {
        let next = get(info);
        if limit == 0 || (next > 0 && next < limit) { limit = next; }
    }
    limit
}
fn frequency_range(infos: &[VibratorInfo], resolution: f32) -> Option<(f32, f32)> {
    let (mut lower, mut upper) = infos[0].frequency_profile().range_hz()?;
    for info in &infos[1..] {
        let (lo, hi) = info.frequency_profile().range_hz()?;
        if lo >= upper || hi <= lower || (lower - lo).abs() % resolution > 1e-5 {
            return None;
        }
        lower = lower.max(lo);
        upper = upper.min(hi);
    }
    if upper - lower < resolution { None } else { Some((lower, upper)) }
}
fn frequency_profile(infos: &[VibratorInfo]) -> FrequencyProfile {
    let resolution = float_property(infos, |i| i.frequency_profile().resolution_hz());
    let resonant = float_property(infos, |i| i.frequency_profile().resonant_hz());
    let range = frequency_range(infos, resolution);
    if range.is_none() || resolution.is_nan() {
        return FrequencyProfile::new(resonant, f32::NAN, resolution, None);
    }
    let (lower, upper) = range.expect("checked intersection");
    // These original Math.round operands are nonnegative profile indices/counts.
    let count = (1.0_f32 + (upper - lower) / resolution).round() as usize;
    let mut amplitudes = vec![f32::MAX; count];
    for info in infos {
        let profile = info.frequency_profile();
        let start = ((lower - profile.range_hz().expect("intersected range").0) / resolution)
            .round() as i32;
        if start < 0 || start as usize + count > profile.max_amplitudes().len() {
            crate::native_log_output::warning_record(crate::native_log_output::SYSTEM, "Vibrator",
                &format!("Error calculating the intersection of vibrator frequency profiles: attempted to fetch from vibrator {} max amplitude with bad index {start}", info.id()));
            return FrequencyProfile::new(resonant, f32::NAN, f32::NAN, None);
        }
        for (value, &next) in amplitudes.iter_mut()
            .zip(&profile.max_amplitudes()[start as usize..start as usize + count]) {
            // Math.min preserves negative zero. Valid profiles exclude NaN amplitudes.
            *value = if *value == 0.0 && next == 0.0 && (value.is_sign_negative() || next.is_sign_negative()) {
                -0.0
            } else { value.min(next) };
        }
    }
    FrequencyProfile::new(resonant, lower, resolution, Some(&amplitudes))
}

pub(super) fn merged(infos: &[InfoLease]) -> InfoLease {
    let infos = infos.iter().map(InfoLease::snapshot).collect::<Vec<_>>();
    let profile = frequency_profile(&infos);
    // Java compound &= narrows each long getCapabilities to the original int accumulator.
    let mut capabilities = infos.iter().fold(-1_i32, |mask, info| mask & info.capabilities() as i32);
    if profile.is_empty() { capabilities &= !(1 << 9); }
    let mut value = Builder::new(-1);
    value.set_capabilities(capabilities as i64);
    if infos.iter().all(|info| info.supported_effects().is_some()) {
        let effects: Vec<i32> = infos[0].supported_effects().expect("known support").iter()
            .filter(|id| infos[1..].iter().all(|info| info.supported_effects().unwrap().contains(id)))
            .copied().collect();
        value.set_supported_effects(Some(&effects));
    }
    if infos.iter().all(|info| info.supported_braking().is_some()) {
        let braking: Vec<i32> = infos[0].supported_braking().expect("known support").iter()
            .filter(|id| infos[1..].iter().all(|info| info.supported_braking().unwrap().contains(id)))
            .copied().collect();
        value.set_supported_braking(Some(&braking));
    }
    for (&id, &duration) in infos[0].supported_primitives() {
        if duration == 0 { continue; }
        let mut duration = duration;
        let mut supported = true;
        for info in &infos[1..] {
            let next = info.supported_primitives().get(&id).copied().unwrap_or(0);
            if next == 0 { supported = false; break; }
            duration = duration.max(next);
        }
        if supported { value.set_supported_primitive(id, duration); }
    }
    value.set_primitive_delay_max(integer_limit(&infos, VibratorInfo::primitive_delay_max));
    value.set_composition_size_max(integer_limit(&infos, VibratorInfo::composition_size_max));
    value.set_pwle_primitive_duration_max(integer_limit(&infos, VibratorInfo::pwle_primitive_duration_max));
    value.set_pwle_size_max(integer_limit(&infos, VibratorInfo::pwle_size_max));
    value.set_q_factor(float_property(&infos, VibratorInfo::q_factor));
    value.set_frequency_profile(Arc::new(profile));
    InfoLease::new(Arc::new(value.build()))
}
