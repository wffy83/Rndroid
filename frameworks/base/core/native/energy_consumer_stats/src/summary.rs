// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/power/EnergyConsumerStats.java
// Copyright (C) 2020 The Android Open Source Project

//! Android 14 EnergyConsumerStats summary Parcel, owned by the shared Framework value.
//! BatteryStatsImpl supplies its original Parcel; this module does not own an alternate file.

use super::{EnergyConsumerConfig, EnergyConsumerStats};
use crate::native_long_multi_state_counter::LongMultiStateCounter;
use std::sync::Arc;

/// The narrow primitive operations used by EnergyConsumerStats' original summary format.
/// The BatteryStatsImpl caller adapts its existing libbinder Parcel rather than copying this
/// value owner or introducing a second Parcelable format.
pub trait EnergySummaryParcel {
    /// Current byte cursor, for the original entry-count backpatch.
    fn position(&self) -> usize;
    /// Sets the byte cursor after a completed entry-count backpatch.
    fn seek(&mut self, position: usize);
    /// Remaining bytes in the same Parcel.
    fn remaining_bytes(&self) -> usize;
    /// Writes one original Parcel int.
    fn write_i32(&mut self, value: i32) -> Result<(), String>;
    /// Writes one original Parcel long.
    fn write_i64(&mut self, value: i64) -> Result<(), String>;
    /// Writes a nullable, unmodified UTF-16 String.
    fn write_string16(&mut self, value: Option<&[u16]>) -> Result<(), String>;
    /// Reads one original Parcel int, including its zero-on-short-read behavior.
    fn read_i32(&mut self) -> i32;
    /// Reads one original Parcel long.
    fn read_i64(&mut self) -> i64;
    /// Reads a nullable, unmodified UTF-16 String.
    fn read_string16(&mut self) -> Result<Option<Vec<u16>>, String>;
}

fn count(value: usize) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| "EnergyConsumerStats summary count exceeds i32".into())
}

fn read_array_count(value: i32, item_min_bytes: usize, input: &impl EnergySummaryParcel)
    -> Result<Option<usize>, String> {
    if value < 0 {
        return Ok(None);
    }
    let value = value as usize;
    if value > input.remaining_bytes() / item_min_bytes {
        return Err("EnergyConsumerStats summary array exceeds Parcel data".into());
    }
    Ok(Some(value))
}

fn write_string_array(
    values: &[Option<Vec<u16>>],
    out: &mut impl EnergySummaryParcel,
) -> Result<(), String> {
    out.write_i32(count(values.len())?)?;
    for value in values {
        out.write_string16(value.as_deref())?;
    }
    Ok(())
}

fn read_string_array(
    input: &mut impl EnergySummaryParcel,
) -> Result<Option<Vec<Option<Vec<u16>>>>, String> {
    let Some(length) = read_array_count(input.read_i32(), 4, input)? else {
        return Ok(None);
    };
    let mut values = Vec::new();
    values.try_reserve_exact(length)
        .map_err(|_| "EnergyConsumerStats String[] allocation failed".to_owned())?;
    for _ in 0..length {
        values.push(input.read_string16()?);
    }
    Ok(Some(values))
}

impl EnergyConsumerConfig {
    /// `Config.writeToParcel`, including each array's own length prefix.
    pub fn write_optional_summary(
        config: Option<&Self>,
        out: &mut impl EnergySummaryParcel,
    ) -> Result<(), String> {
        let Some(config) = config else {
            return out.write_i32(0);
        };
        out.write_i32(1)?;
        let standard_count = count(config.supported_standard_buckets.len())?;
        out.write_i32(standard_count)?;
        out.write_i32(standard_count)?;
        for supported in &config.supported_standard_buckets {
            out.write_i32(i32::from(*supported))?;
        }
        write_string_array(&config.custom_bucket_names, out)?;
        let multi_state_indices: Vec<_> = config.supported_multi_state_buckets.iter()
            .enumerate().filter_map(|(index, supported)| supported.then_some(index)).collect();
        let multi_state_count = count(multi_state_indices.len())?;
        out.write_i32(multi_state_count)?;
        out.write_i32(multi_state_count)?;
        for index in multi_state_indices {
            out.write_i32(count(index)?)?;
        }
        write_string_array(&config.state_names, out)
    }

    /// `Config.createFromParcel`, keeping null arrays' constructor defaults and UTF-16 units.
    pub fn read_optional_summary(
        input: &mut impl EnergySummaryParcel,
    ) -> Result<Option<Self>, String> {
        if input.read_i32() == 0 {
            return Ok(None);
        }
        let standard_count = input.read_i32();
        let standard_count = usize::try_from(standard_count)
            .map_err(|_| "negative EnergyConsumerStats standard bucket count".to_owned())?;
        if input.read_i32() != count(standard_count)? {
            return Err("EnergyConsumerStats boolean[] length mismatch".into());
        }
        if standard_count > input.remaining_bytes() / 4 {
            return Err("EnergyConsumerStats boolean[] exceeds Parcel data".into());
        }
        let mut supported_standard_buckets = Vec::new();
        supported_standard_buckets.try_reserve_exact(standard_count)
            .map_err(|_| "EnergyConsumerStats boolean[] allocation failed".to_owned())?;
        for _ in 0..standard_count {
            supported_standard_buckets.push(input.read_i32() != 0);
        }
        let custom_bucket_names = read_string_array(input)?.unwrap_or_default();
        let multi_state_count = input.read_i32();
        let multi_state_count = usize::try_from(multi_state_count)
            .map_err(|_| "negative EnergyConsumerStats multi-state count".to_owned())?;
        if input.read_i32() != count(multi_state_count)? {
            return Err("EnergyConsumerStats int[] length mismatch".into());
        }
        if multi_state_count > input.remaining_bytes() / 4 {
            return Err("EnergyConsumerStats int[] exceeds Parcel data".into());
        }
        let bucket_count = standard_count.checked_add(custom_bucket_names.len())
            .ok_or_else(|| "EnergyConsumerStats bucket count overflow".to_owned())?;
        let mut supported_multi_state_buckets = vec![false; bucket_count];
        for _ in 0..multi_state_count {
            let index = usize::try_from(input.read_i32())
                .map_err(|_| "negative EnergyConsumerStats multi-state bucket".to_owned())?;
            // Config constructor indexes the standard support array before setting its bucket.
            let supported = *supported_standard_buckets.get(index)
                .ok_or_else(|| "EnergyConsumerStats multi-state bucket out of range".to_owned())?;
            if supported {
                supported_multi_state_buckets[index] = true;
            }
        }
        let state_names = read_string_array(input)?
            .unwrap_or_else(|| vec![Some(Vec::new())]);
        Ok(Some(Self { supported_standard_buckets, custom_bucket_names,
            supported_multi_state_buckets, state_names }))
    }
}

impl EnergyConsumerStats {
    /// `EnergyConsumerStats.writeSummaryToParcel` for the nullable global or UID value.
    pub fn write_optional_summary(
        stats: Option<&Self>,
        out: &mut impl EnergySummaryParcel,
    ) -> Result<(), String> {
        let Some(stats) = stats else {
            return out.write_i32(0);
        };
        out.write_i32(count(stats.config.bucket_count())?)?;
        let count_position = out.position();
        out.write_i32(0)?;
        let mut written = 0_i32;
        for (index, charge_uc) in stats.charge_uc.iter().enumerate() {
            if *charge_uc <= 0 {
                continue;
            }
            out.write_i32(count(index)?)?;
            out.write_i64(*charge_uc)?;
            if let Some(counter) = stats.multi_state.as_ref()
                .and_then(|values| values.get(index)).and_then(Option::as_ref) {
                out.write_i32(1)?;
                let counts = counter.counts().map_err(|error| error.to_string())?;
                out.write_i32(count(counts.len())?)?;
                for value in counts {
                    out.write_i64(value)?;
                }
            } else {
                out.write_i32(0)?;
            }
            written = written.wrapping_add(1);
        }
        let end = out.position();
        out.seek(count_position);
        out.write_i32(written)?;
        out.seek(end);
        Ok(())
    }

    /// `createAndReadSummaryFromParcel`: consumes all entries even when the current config is
    /// absent or incompatible; only a compatible value with positive charge is retained.
    pub fn read_optional_summary(
        config: Option<Arc<EnergyConsumerConfig>>,
        input: &mut impl EnergySummaryParcel,
        mut on_bucket_mismatch: impl FnMut(i32, usize),
    ) -> Result<Option<Self>, String> {
        let array_size = input.read_i32();
        if array_size == 0 {
            return Ok(None);
        }
        let bucket_count = usize::try_from(array_size)
            .map_err(|_| "negative EnergyConsumerStats bucket count".to_owned())?;
        let incompatible = config.as_ref().map_or(false, |config|
            config.bucket_count() != bucket_count);
        if let Some(config) = config.as_ref().filter(|_| incompatible) {
            on_bucket_mismatch(array_size, config.bucket_count());
        }
        let mut stats = config.as_ref().map(|config| Self::new(Arc::clone(config)));
        let entry_count = input.read_i32();
        for _ in 0..entry_count {
            let index = input.read_i32();
            let charge_uc = input.read_i64();
            let counts = if input.read_i32() != 0 {
                let state_count = usize::try_from(input.read_i32())
                    .map_err(|_| "negative LongMultiStateCounter state count".to_owned())?;
                if state_count > input.remaining_bytes() / 8 {
                    return Err("LongMultiStateCounter data exceeds Parcel".into());
                }
                let mut counts = Vec::new();
                counts.try_reserve_exact(state_count)
                    .map_err(|_| "LongMultiStateCounter allocation failed".to_owned())?;
                for _ in 0..state_count {
                    counts.push(input.read_i64());
                }
                Some(counts)
            } else {
                None
            };
            let index = usize::try_from(index)
                .map_err(|_| "negative EnergyConsumerStats bucket index".to_owned())?;
            if let Some(stats) = stats.as_mut() {
                if index < stats.charge_uc.len() {
                    if stats.config.supported(index) {
                        stats.charge_uc[index] = charge_uc;
                    }
                    if let Some(counts) = counts.filter(|counts|
                        counts.len() == stats.config.state_names.len()) {
                        let counters = stats.multi_state.get_or_insert_with(||
                            (0..stats.config.bucket_count()).map(|_| None).collect());
                        counters[index] = Some(LongMultiStateCounter::from_counts(&counts).map_err(|error| error.to_string())?);
                    }
                }
            }
        }
        if incompatible || !stats.as_ref().map_or(false, |stats|
            stats.charge_uc.iter().any(|charge| *charge > 0)) {
            return Ok(None);
        }
        Ok(stats)
    }
}
