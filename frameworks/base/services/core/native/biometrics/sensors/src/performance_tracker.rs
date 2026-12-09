// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/PerformanceTracker.java
// Copyright (C) 2020 The Android Open Source Project

//! PerformanceTracker's original per-sensor shared instances. This startup/death
//! component implements only the HAL-death counter; authentication counters are
//! not manufactured by registration or death handling.
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};

static TRACKERS: Lazy<Mutex<BTreeMap<i32, Arc<PerformanceTracker>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

/// Same sensor's PerformanceTracker, allocated at the original first getter.
pub struct PerformanceTracker { hal_deaths: AtomicI32 }
impl PerformanceTracker {
    /// Original getInstanceForSensorId. The map belongs to services, not a HAL
    /// Binder, provider-local cache or independently installed component.
    pub fn for_sensor(sensor: i32) -> Arc<Self> {
        Arc::clone(TRACKERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(sensor).or_insert_with(|| Arc::new(Self { hal_deaths: AtomicI32::new(0) })))
    }
    /// Original integer increment, including Java's wrapping bit value.
    pub fn increment_hal_death_count(&self) { self.hal_deaths.fetch_add(1, Ordering::Relaxed); }
    /// Original getHALDeathCount, not a readiness or daemon-generation projection.
    pub fn hal_death_count(&self) -> i32 { self.hal_deaths.load(Ordering::Relaxed) }
}
