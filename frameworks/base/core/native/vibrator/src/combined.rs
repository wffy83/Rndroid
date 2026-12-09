// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CombinedVibration value/builders for admitted Framework effects, not playback.
//! No Parcel, haptic-candidate API or mutable Java collection compatibility is supplied.
#![allow(missing_docs)]
use crate::native_vibration_effect::{VibrationEffect, invalid, exception};
use binder::ExceptionCode;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Mono(Arc<VibrationEffect>),
    Stereo(BTreeMap<i32, Arc<VibrationEffect>>),
    Sequential { effects: Vec<Arc<CombinedVibration>>, delays: Vec<i32> },
}
#[derive(Clone, Debug, PartialEq)]
pub struct CombinedVibration { kind: Kind }
impl CombinedVibration {
    pub fn parallel(effect: Arc<VibrationEffect>) -> binder::Result<Self> {
        let value = Self { kind: Kind::Mono(effect) };
        value.validate()?;
        Ok(value)
    }
    pub fn kind(&self) -> &Kind { &self.kind }
    pub fn has_vibrator(&self, id: i32) -> bool {
        match &self.kind {
            Kind::Mono(_) => true,
            Kind::Stereo(effects) => effects.contains_key(&id),
            Kind::Sequential { effects, .. } => effects.iter().any(|effect| effect.has_vibrator(id)),
        }
    }
    pub fn duration(&self) -> i64 {
        match &self.kind {
            Kind::Mono(effect) => effect.duration(),
            Kind::Stereo(effects) => {
                let mut maximum = i64::MIN;
                let mut unknown = false;
                for effect in effects.values() {
                    let duration = effect.duration();
                    if duration == i64::MAX { return duration; }
                    maximum = maximum.max(duration);
                    unknown |= duration < 0;
                }
                if unknown { -1 } else { maximum }
            },
            Kind::Sequential { effects, delays } => {
                let mut total = 0i64;
                let mut unknown = false;
                for effect in effects {
                    let duration = effect.duration();
                    if duration == i64::MAX { return duration; }
                    total = total.wrapping_add(duration);
                    unknown |= duration < 0;
                }
                if unknown { return -1; }
                for delay in delays { total = total.wrapping_add(i64::from(*delay)); }
                total
            },
        }
    }
    pub fn validate(&self) -> binder::Result<()> {
        match &self.kind {
            Kind::Mono(effect) => effect.validate(),
            Kind::Stereo(effects) => {
                if effects.is_empty() { return Err(invalid("There should be at least one effect set for a combined effect")); }
                for effect in effects.values() { effect.validate()?; }
                Ok(())
            },
            Kind::Sequential { effects, delays } => {
                if effects.is_empty() { return Err(invalid("There should be at least one effect set for a combined effect")); }
                if effects.len() != delays.len() { return Err(invalid("Effect and delays should have equal length")); }
                if delays.iter().any(|delay| *delay < 0) {
                    return Err(invalid(&format!("Delays must all be >= 0 (delays={delays:?})")));
                }
                for effect in effects {
                    if matches!(effect.kind(), Kind::Sequential { .. }) {
                        return Err(invalid("There should be no nested sequential effects in a combined effect"));
                    }
                    effect.validate()?;
                }
                Ok(())
            },
        }
    }
}
#[derive(Default)]
pub struct ParallelCombination { effects: BTreeMap<i32, Arc<VibrationEffect>> }
impl ParallelCombination {
    pub fn new() -> Self { Self::default() }
    pub fn add_vibrator(&mut self, id: i32, effect: Arc<VibrationEffect>) -> &mut Self {
        self.effects.insert(id, effect);
        self
    }
    pub fn combine(&self) -> binder::Result<CombinedVibration> {
        if self.effects.is_empty() { return Err(empty()); }
        let value = CombinedVibration { kind: Kind::Stereo(self.effects.clone()) };
        value.validate()?;
        Ok(value)
    }
}
#[derive(Default)]
pub struct SequentialCombination { effects: Vec<Arc<CombinedVibration>>, delays: Vec<i32> }
impl SequentialCombination {
    pub fn new() -> Self { Self::default() }
    pub fn add_next(&mut self, effect: Arc<CombinedVibration>, delay: i32) -> &mut Self {
        if let Kind::Sequential { effects, delays } = effect.kind() {
            let first = self.delays.len();
            self.effects.extend(effects.iter().cloned());
            self.delays.extend(delays);
            self.delays[first] = delay.wrapping_add(self.delays[first]);
        } else {
            self.effects.push(effect);
            self.delays.push(delay);
        }
        self
    }
    pub fn combine(&self) -> binder::Result<CombinedVibration> {
        if self.effects.is_empty() { return Err(empty()); }
        let value = CombinedVibration { kind: Kind::Sequential {
            effects: self.effects.clone(), delays: self.delays.clone() } };
        value.validate()?;
        Ok(value)
    }
}
fn empty() -> binder::Status {
    exception("java.lang.IllegalStateException", ExceptionCode::ILLEGAL_STATE,
        "Combination must have at least one element to combine.")
}
