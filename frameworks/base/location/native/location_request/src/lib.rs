// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/location/java/android/location/LocationRequest.java
// Copyright (C) 2012 The Android Open Source Project

//! Immutable android.location.LocationRequest value for the reached API-34 idle prefetch.
//!
//! This is the value built by Builder(0).setQuality(HIGH_ACCURACY).setMaxUpdates(1),
//! not a LocationManager client or a location authority. Other Builder operations are not
//! exposed by this reached slice. Its constant inputs satisfy the original range/quality,
//! max-update and non-passive-build checks; the original fields are retained unchanged.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_location_request;
#[cfg(not(native_framework_libcore))]
extern crate native_power_manager_interface;

use crate::native_power_manager_interface::WorkSource;

#[derive(Clone, Debug)]
pub struct LocationRequest {
    fields: LocationRequestFields,
}

#[derive(Clone, Debug)]
pub struct LocationRequestFields {
    pub provider: Option<String>,
    pub interval_millis: i64,
    pub quality: i32,
    pub expire_at_realtime_millis: i64,
    pub duration_millis: i64,
    pub max_updates: i32,
    pub min_update_interval_millis: i64,
    pub min_update_distance_meters: f32,
    pub max_update_delay_millis: i64,
    pub hidden_from_app_ops: bool,
    pub adas_gnss_bypass: bool,
    pub bypass: bool,
    pub low_power: bool,
    pub work_source: WorkSource,
}

impl LocationRequest {
    pub fn single_high_accuracy() -> Self {
        Self { fields: LocationRequestFields {
            provider: None,
            interval_millis: 0,
            quality: 100,
            expire_at_realtime_millis: i64::MAX,
            duration_millis: i64::MAX,
            max_updates: 1,
            // build stores min(IMPLICIT_MIN_UPDATE_INTERVAL, interval), NOT the computed
            // getMinUpdateIntervalMillis value. Preserve the implicit -1 field.
            min_update_interval_millis: -1,
            min_update_distance_meters: 0.0,
            max_update_delay_millis: 0,
            hidden_from_app_ops: false,
            adas_gnss_bypass: false,
            bypass: false,
            low_power: false,
            // new WorkSource(null) is an empty, non-null WorkSource.
            work_source: WorkSource::default(),
        } }
    }
    pub fn fields(&self) -> &LocationRequestFields { &self.fields }
}
