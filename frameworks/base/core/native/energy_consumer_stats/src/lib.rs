// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/power/EnergyConsumerStats.java
// Copyright (C) 2020 The Android Open Source Project

//! Reached VM-free EnergyConsumerStats state, backed by the original libbattery counter.
//! This is the Framework shared owner, not a BatteryStats-private counter algorithm.

use crate::native_long_multi_state_counter::LongMultiStateCounter;
use std::sync::Arc;

mod summary;
pub use summary::EnergySummaryParcel;

/// EnergyConsumerStats' fixed standard bucket count for Android 14.
pub const STANDARD_BUCKET_COUNT: usize = 10;
/// The five BatteryConsumer process states, including UNSPECIFIED.
pub const PROCESS_STATE_COUNT: u16 = 5;
const UNAVAILABLE: i64 = -1;

/// The same immutable Config object is retained by global and per-UID stats.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnergyConsumerConfig {
    /// Standard buckets exposed by the live PowerStats energy consumer list.
    pub supported_standard_buckets: Vec<bool>,
    /// Ordinal names of OTHER energy consumers.
    pub custom_bucket_names: Vec<Option<Vec<u16>>>,
    /// The original Config's per-bucket multi-state availability, including custom buckets.
    pub supported_multi_state_buckets: Vec<bool>,
    /// BatteryConsumer process-state names serialized with this Config.
    pub state_names: Vec<Option<Vec<u16>>>,
}

impl EnergyConsumerConfig {
    fn bucket_count(&self) -> usize {
        self.supported_standard_buckets.len() + self.custom_bucket_names.len()
    }

    fn supported(&self, bucket: usize) -> bool {
        if bucket < self.supported_standard_buckets.len() {
            self.supported_standard_buckets[bucket]
        } else {
            bucket < self.bucket_count()
        }
    }

    fn multi_state(&self, bucket: usize) -> bool {
        self.supported_multi_state_buckets.get(bucket).copied().unwrap_or(false)
            && self.supported(bucket)
    }
}

/// Current EnergyConsumerStats value for the reached BatteryStats UID/global owners.
/// multi_state / member / original per-bucket scalar counters / stats retirement or replacement.
pub struct EnergyConsumerStats {
    config: Arc<EnergyConsumerConfig>,
    charge_uc: Vec<i64>,
    multi_state: Option<Vec<Option<LongMultiStateCounter>>>,
    state: Option<u16>,
}

impl EnergyConsumerStats {
    /// Creates the original availability array from the shared Config.
    pub fn new(config: Arc<EnergyConsumerConfig>) -> Self {
        let charge_uc = (0..config.bucket_count())
            .map(|bucket| {
                if config.supported(bucket) {
                    0
                } else {
                    UNAVAILABLE
                }
            })
            .collect();
        Self {
            config,
            charge_uc,
            multi_state: None,
            state: None,
        }
    }

    /// EnergyConsumerStats.setState: allocate supported multi-state buckets in index order.
    pub fn set_state(&mut self, state: u16, timestamp_ms: i64) -> Result<(), String> {
        if state >= PROCESS_STATE_COUNT {
            return Err(format!("invalid EnergyConsumerStats state {state}"));
        }
        self.state = Some(state);
        let counters = self
            .multi_state
            .get_or_insert_with(|| (0..self.config.bucket_count()).map(|_| None).collect());
        for (index, slot) in counters.iter_mut().enumerate() {
            if slot.is_none() && self.config.multi_state(index) {
                let counter = LongMultiStateCounter::new(i32::from(PROCESS_STATE_COUNT)).map_err(|error| error.to_string())?;
                counter.update_value(0, timestamp_ms).map_err(|error| error.to_string())?;
                *slot = Some(counter);
            }
            if let Some(counter) = slot {
                counter.set_state(i32::from(state), timestamp_ms).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    /// Adds an OTHER ordinal charge through the same UID EnergyConsumerStats instance.
    pub fn update_custom_bucket(&mut self, ordinal: usize, charge_uc: i64, timestamp_ms: i64) -> Result<(), String> {
        if ordinal >= self.config.custom_bucket_names.len() {
            crate::native_log_output::error(
                crate::native_log_output::SYSTEM,
                "MeasuredEnergyStats",
                &format!("Attempted to update invalid custom bucket {ordinal}"),
            );
            return Ok(());
        }
        self.update_bucket(STANDARD_BUCKET_COUNT + ordinal, charge_uc, timestamp_ms)
    }

    /// Updates one supported standard bucket on the global instance at the caller's clock slot.
    pub fn update_standard_bucket(&mut self, bucket: usize, charge_uc: i64, timestamp_ms: i64) -> Result<(), String> {
        if bucket >= STANDARD_BUCKET_COUNT {
            crate::native_log_wtf::wtf_stack(
                crate::native_log_wtf::SYSTEM,
                "MeasuredEnergyStats",
                &format!("Invalid standard power bucket {bucket}"),
            );
            return Ok(());
        }
        self.update_bucket(bucket, charge_uc, timestamp_ms)
    }

    fn update_bucket(&mut self, bucket: usize, charge_uc: i64, timestamp_ms: i64) -> Result<(), String> {
        let Some(current) = self.charge_uc.get_mut(bucket) else { return Ok(()); };
        if *current < 0 {
            crate::native_log_wtf::wtf_stack(crate::native_log_wtf::SYSTEM, "MeasuredEnergyStats",
                &format!("Attempting to add {charge_uc} to unavailable bucket {bucket} whose value was {current}"));
            return Ok(());
        }
        *current = current.wrapping_add(charge_uc);
        if self.state.is_some() && self.config.multi_state(bucket) {
            if let Some(Some(counter)) = self
                .multi_state
                .as_ref()
                .and_then(|slots| slots.get(bucket))
            {
                counter.update_value(*current, timestamp_ms).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    /// EnergyConsumerStats.resetIfNotNull preserves availability and current state.
    pub fn reset(&mut self) {
        for charge in &mut self.charge_uc {
            if *charge >= 0 {
                *charge = 0;
            }
        }
        if let Some(counters) = &self.multi_state {
            for counter in counters.iter().flatten() {
                counter.reset();
            }
        }
    }
}
