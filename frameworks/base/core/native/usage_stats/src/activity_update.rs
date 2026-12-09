// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/usage/UsageStats.java
// Copyright (C) 2014 The Android Open Source Project

//! Original UsageStats activity instance accounting, on that same Framework object's fields.
use super::{ActivityStates, ForegroundServiceStates, UsageStats};
use std::sync::PoisonError;

impl UsageStats {
    fn foreground(&self) -> bool { self.activities.lock().unwrap_or_else(PoisonError::into_inner)
        .values().any(|event| *event == 1) }
    fn visible(&self) -> bool { self.activities.lock().unwrap_or_else(PoisonError::into_inner)
        .values().any(|event| *event == 1 || *event == 2) }
    fn increment_foreground(&mut self, time: i64) {
        if time > self.scalars.last_time_used {
            self.scalars.total_time_in_foreground = self.scalars.total_time_in_foreground
                .wrapping_add(time.wrapping_sub(self.scalars.last_time_used));
            self.scalars.last_time_used = time;
        }
    }
    fn increment_visible(&mut self, time: i64) {
        if time > self.scalars.last_time_visible {
            self.scalars.total_time_visible = self.scalars.total_time_visible
                .wrapping_add(time.wrapping_sub(self.scalars.last_time_visible));
            self.scalars.last_time_visible = time;
        }
    }

    /// Original updateActivity for the issued RESUMED/PAUSED/STOPPED/DESTROYED family.
    /// Instance identity, not class name, controls the same sparse activity map.
    pub fn update_activity(&mut self, time: i64, event: i32, instance: i32) {
        if !matches!(event, 1 | 2 | 23 | 24) { return; }
        let previous = self.activities.lock().unwrap_or_else(PoisonError::into_inner)
            .get(&instance).copied();
        match previous {
            Some(1) => { self.increment_foreground(time); self.increment_visible(time); },
            Some(2) => self.increment_visible(time),
            _ => {},
        }
        match event {
            1 => {
                if !self.visible() {
                    self.scalars.last_time_used = time;
                    self.scalars.last_time_visible = time;
                } else if !self.foreground() { self.scalars.last_time_used = time; }
                self.activities.lock().unwrap_or_else(PoisonError::into_inner).insert(instance, event);
            },
            2 => {
                if !self.visible() { self.scalars.last_time_visible = time; }
                self.activities.lock().unwrap_or_else(PoisonError::into_inner).insert(instance, event);
            },
            _ => { self.activities.lock().unwrap_or_else(PoisonError::into_inner).remove(&instance); },
        }
        self.scalars.end_time_stamp = time;
        if event == 1 { self.scalars.launch_count = self.scalars.launch_count.wrapping_add(1); }
    }

    /// Original FLUSH_TO_DISK/DEVICE_SHUTDOWN update of every active activity/service.
    pub fn flush_usage(&mut self, time: i64) {
        if self.foreground() { self.increment_foreground(time); }
        if self.visible() { self.increment_visible(time); }
        if !self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            && time > self.scalars.last_time_foreground_service_used {
            self.scalars.total_time_foreground_service_used = self.scalars.total_time_foreground_service_used
                .wrapping_add(time.wrapping_sub(self.scalars.last_time_foreground_service_used));
            self.scalars.last_time_foreground_service_used = time;
        }
        self.scalars.end_time_stamp = time;
    }

    /// Original rollover locals retain these SAME mutable maps across loadActiveStats;
    /// UsageStats' copy constructor above still independently clones each map.
    pub fn activity_states(&self) -> ActivityStates { self.activities.clone() }
    /// Original ArrayMap<String,Integer> retained by continueForegroundService.
    pub fn foreground_service_states(&self) -> ForegroundServiceStates {
        self.foreground_services.clone()
    }
    /// Original prune clears the String-keyed chooser map, not its independent token map.
    pub fn clear_chooser_counts(&mut self) { self.chooser_counts.clear(); }
    /// END_OF_DAY does not clear the map or increment launches.
    pub fn end_activity_day(&mut self, time: i64) {
        if self.foreground() { self.increment_foreground(time); }
        if self.visible() { self.increment_visible(time); }
        self.scalars.end_time_stamp = time;
    }
    /// ROLLOVER_FOREGROUND_SERVICE accounts time without changing its live map.
    pub fn rollover_foreground_services(&mut self, time: i64) {
        if !self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            && time > self.scalars.last_time_foreground_service_used {
            self.scalars.total_time_foreground_service_used = self.scalars.total_time_foreground_service_used
                .wrapping_add(time.wrapping_sub(self.scalars.last_time_foreground_service_used));
            self.scalars.last_time_foreground_service_used = time;
        }
        self.scalars.end_time_stamp = time;
    }
    /// Original update of a continuing service (21), including replacement in the same map.
    pub fn continue_foreground_service(&mut self, class: &str, time: i64, event: i32) {
        if event == 19 {
            let previous = self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner)
                .iter().find(|(name, _)| name == class).map(|(_, event)| *event);
            if matches!(previous, Some(19 | 21)) { self.rollover_foreground_services(time); }
            if self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
                self.scalars.last_time_foreground_service_used = time;
            }
        } else if event == 21 { self.scalars.last_time_foreground_service_used = time; }
        else { self.scalars.end_time_stamp = time; return; }
        let mut services = self.foreground_services.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, current)) = services.iter_mut().find(|(name, _)| name == class) { *current = event; }
        else {
            let hash = |name: &str| name.encode_utf16().fold(0_i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
            let index = services.iter().position(|(name, _)| hash(name) > hash(class))
                .unwrap_or(services.len());
            services.insert(index, (class.to_owned(), event));
        }
        self.scalars.end_time_stamp = time;
    }
}
