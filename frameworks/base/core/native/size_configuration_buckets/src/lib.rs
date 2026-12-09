// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/SizeConfigurationBuckets.java
// Copyright (C) 2021 The Android Open Source Project

//! Android 14 android.window.SizeConfigurationBuckets, shared by client and server.
use crate::native_configuration::Configuration;
use std::collections::BTreeSet;

const SCREEN_LAYOUT: u32 = 0x100;
const SCREEN_SIZE: u32 = 0x400;
const SMALLEST_SCREEN_SIZE: u32 = 0x800;
const SIZE_MASK: i32 = 0xf;
const LONG_MASK: i32 = 0x30;
const NON_SIZE_MASK: i32 = 0xc0 | 0x300 | 0x1000_0000;

#[derive(Clone)]
/// Original sorted threshold arrays and the independent screen-layout-long presence fact.
pub struct SizeConfigurationBuckets {
    horizontal: Option<Vec<i32>>,
    vertical: Option<Vec<i32>>,
    smallest: Option<Vec<i32>>,
    screen_layout_size: Option<Vec<i32>>,
    screen_layout_long_set: bool,
}

impl SizeConfigurationBuckets {
    // The real Resources.getSizeConfigurations array supplies this constructor.
    // SparseIntArray.copyKeys yields sorted unique keys, or null when empty.
    /// Copies sorted unique qualifier thresholds from the actual Resources array.
    pub fn new(configurations: &[Configuration]) -> Self {
        let mut horizontal = BTreeSet::new();
        let mut vertical = BTreeSet::new();
        let mut smallest = BTreeSet::new();
        let mut layout = BTreeSet::new();
        let mut long_set = false;
        for value in configurations.iter().rev() {
            if value.screen_width_dp != 0 { horizontal.insert(value.screen_width_dp); }
            if value.screen_height_dp != 0 { vertical.insert(value.screen_height_dp); }
            if value.smallest_screen_width_dp != 0 { smallest.insert(value.smallest_screen_width_dp); }
            if value.screen_layout & SIZE_MASK != 0 { layout.insert(value.screen_layout & SIZE_MASK); }
            if value.screen_layout & LONG_MASK != 0 { long_set = true; }
        }
        fn keys(values: BTreeSet<i32>) -> Option<Vec<i32>> {
            if values.is_empty() { None } else { Some(values.into_iter().collect()) }
        }
        Self { horizontal: keys(horizontal), vertical: keys(vertical),
            smallest: keys(smallest), screen_layout_size: keys(layout),
            screen_layout_long_set: long_set }
    }

    /// Original generated Parcelable body. The caller supplies the AIDL nullable marker;
    /// each threshold array keeps null distinct from a present empty array.
    pub fn write_to_parcel_original(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let arrays = [&self.horizontal, &self.vertical, &self.smallest, &self.screen_layout_size];
        let mut flags = if self.screen_layout_long_set { 0x10_i32 } else { 0 };
        for (index, array) in arrays.iter().enumerate() {
            if array.is_some() { flags |= 1 << index; }
        }
        // Parcel.writeByte writes an int, not one unaligned byte.
        parcel.write(&flags).map_err(parcel_failure)?;
        for array in arrays.into_iter().flatten() {
            parcel.write(array).map_err(parcel_failure)?;
        }
        Ok(())
    }

    /// Original generated Parcel constructor, including each flag/nullable array read.
    pub fn read_from_parcel_original(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let flags = parcel.read::<i32>().map_err(parcel_failure)? as i8;
        let read = |mask| -> Result<Option<Vec<i32>>, native_handler_runtime::CallbackFailure> {
            if flags & mask == 0 { Ok(None) } else { parcel.read().map_err(parcel_failure) }
        };
        Ok(Self { horizontal: read(1)?, vertical: read(2)?, smallest: read(4)?,
            screen_layout_size: read(8)?, screen_layout_long_set: flags & 0x10 != 0 })
    }

    /// Original filterDiff: a null bucket object preserves the unfiltered change mask.
    pub fn filter_diff(mut diff: u32, old: &Configuration, new: &Configuration,
        buckets: Option<&Self>) -> u32 {
        let Some(buckets) = buckets else { return diff; };
        if diff & SCREEN_SIZE != 0
            && !crosses(buckets.horizontal.as_deref().unwrap_or(&[]), old.screen_width_dp, new.screen_width_dp)
            && !crosses(buckets.vertical.as_deref().unwrap_or(&[]), old.screen_height_dp, new.screen_height_dp) {
            diff &= !SCREEN_SIZE;
        }
        if diff & SMALLEST_SCREEN_SIZE != 0
            && !crosses(buckets.smallest.as_deref().unwrap_or(&[]), old.smallest_screen_width_dp, new.smallest_screen_width_dp) {
            diff &= !SMALLEST_SCREEN_SIZE;
        }
        if diff & SCREEN_LAYOUT != 0
            && old.screen_layout & NON_SIZE_MASK == new.screen_layout & NON_SIZE_MASK
            && !buckets.crosses_layout_size(old, new)
            && !(buckets.screen_layout_long_set
                && old.screen_layout & LONG_MASK != new.screen_layout & LONG_MASK) {
            diff &= !SCREEN_LAYOUT;
        }
        diff
    }

    fn crosses_layout_size(&self, old: &Configuration, new: &Configuration) -> bool {
        let old_size = old.screen_layout & SIZE_MASK;
        if old_size == new.screen_layout & SIZE_MASK { return false; }
        // Any decrease is a threshold crossing, including a new undefined size.
        if !at_least(new, old_size) { return true; }
        self.screen_layout_size.as_deref().unwrap_or(&[]).iter()
            .any(|size| at_least(old, *size) != at_least(new, *size))
    }
}

fn at_least(configuration: &Configuration, size: i32) -> bool {
    let current = configuration.screen_layout & SIZE_MASK;
    current != 0 && current >= size
}

fn parcel_failure(error: binder::StatusCode) -> native_handler_runtime::CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(error))
}

fn crosses(thresholds: &[i32], first: i32, second: i32) -> bool {
    thresholds.iter().rev().any(|threshold| (first < *threshold && second >= *threshold)
        || (first >= *threshold && second < *threshold))
}
