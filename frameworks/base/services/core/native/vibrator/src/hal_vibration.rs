// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vibrator/HalVibration.java
// Copyright (C) 2023 The Android Open Source Project

//! Original HalVibration instance/end/fallback/query path. updateEffects/scaling, debug formatting
//! and shell waitForEnd are not supplied yet; none is replaced by success or an idle wait stub.
use crate::native_vibration::{CallerInfo, DebugInfo, EndInfo, Status, Vibration, vibration_stats::StatsInfo};
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_framework::native_vibration_effect::{VibrationEffect, combined::CombinedVibration};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

pub struct HalVibration {
    base: Vibration,
    fallbacks: Mutex<BTreeMap<i32, Arc<VibrationEffect>>>,
    effect: Mutex<Arc<CombinedVibration>>,
    original_effect: Mutex<Option<Arc<CombinedVibration>>>,
    status: Mutex<Status>,
    completion: CountDownLatch,
}
impl HalVibration {
    /// The original vibrateInternal caller validates its non-null effect before construction.
    /// Binder token/caller validation stays in the base constructor, before latch initialization.
    pub fn new(token: Option<binder::SpIBinder>, effect: Arc<CombinedVibration>,
        caller_info: Option<Arc<CallerInfo>>) -> binder::Result<Self> {
        let base = Vibration::new(token, caller_info)?;
        let fallbacks = Mutex::new(BTreeMap::new());
        let completion = CountDownLatch::one();
        Ok(Self { base, fallbacks, completion, effect: Mutex::new(effect),
            original_effect: Mutex::new(None), status: Mutex::new(Status::Running) })
    }
    pub fn base(&self) -> &Vibration { &self.base }
    pub fn effect(&self) -> Arc<CombinedVibration> { self.effect.lock().expect("vibration effect").clone() }
    pub fn has_ended(&self) -> bool { *self.status.lock().expect("vibration status") != Status::Running }
    /// Called under the original service lock. Do not combine these separate original field
    /// operations into a new aggregate lock or hold a Rust data guard over stats/latch calls.
    pub fn end(&self, info: &EndInfo) {
        if self.has_ended() { return; }
        *self.status.lock().expect("vibration status") = info.status();
        self.base.stats().report_ended(info.ended_by().map(Arc::as_ref));
        self.completion.count_down();
    }
    pub fn fallback(&self, effect_id: i32) -> Option<Arc<VibrationEffect>> {
        self.fallbacks.lock().expect("vibration fallbacks").get(&effect_id).cloned()
    }
    pub fn add_fallback(&self, effect_id: i32, effect: Arc<VibrationEffect>) {
        let old = self.fallbacks.lock().expect("vibration fallbacks").insert(effect_id, effect);
        drop(old);
    }
    pub fn is_repeating(&self) -> bool { self.effect().duration() == i64::MAX }
    pub fn debug_info(&self) -> DebugInfo {
        let status = *self.status.lock().expect("vibration status");
        let effect = self.effect();
        let original = self.original_effect.lock().expect("original effect").clone();
        DebugInfo::new(status, self.base.stats(), Some(effect), original, 0.0,
            self.base.caller_info.clone())
    }
    pub fn stats_info(&self, completion_uptime: i64) -> StatsInfo {
        // Original generated VibrationReported SINGLE=1 / REPEATED=2 enum values.
        let kind = if self.is_repeating() { 2 } else { 1 };
        let caller = self.base.caller_info();
        let status = *self.status.lock().expect("vibration status");
        StatsInfo::new(caller.uid(), kind, caller.attributes().usage(), status,
            self.base.stats(), completion_uptime)
    }
    pub fn can_pipeline_with(&self, next: &HalVibration) -> bool {
        let caller = self.base.caller_info();
        caller.uid() == next.base.caller_info().uid()
            && caller.attributes().is_flag_set(1 << 3)
            && next.base.caller_info().attributes().is_flag_set(1 << 3)
            && !self.is_repeating()
    }
}
