// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/PackageWatchdog.java
// Copyright (C) 2018 The Android Open Source Project

//! PackageWatchdog-owned state records and API-34 threshold semantics.

use std::collections::VecDeque;

pub const DEFAULT_TRIGGER_FAILURE_DURATION_MILLIS: i64 = 60_000;
pub const DEFAULT_TRIGGER_FAILURE_COUNT: usize = 5;
pub const DEFAULT_OBSERVING_DURATION_MILLIS: i64 = 2 * 24 * 60 * 60 * 1_000;
pub const DEFAULT_DEESCALATION_WINDOW_MILLIS: i64 = 60 * 60 * 1_000;
pub const DEFAULT_BOOT_LOOP_TRIGGER_COUNT: i32 = 5;
pub const DEFAULT_BOOT_LOOP_TRIGGER_WINDOW_MILLIS: i64 = 10 * 60 * 1_000;
pub const NO_HEALTH_CHECK_TIMEOUT: i64 = i64::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureReason {
    Unknown,
    NativeCrash,
    ExplicitHealthCheck,
    AppCrash,
    AppNotResponding,
}

impl FailureReason {
    pub(crate) fn is_immediate(self) -> bool {
        matches!(self, Self::NativeCrash | Self::ExplicitHealthCheck)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(i32)]
pub enum ObserverImpact {
    None = 0,
    Low = 10,
    Medium30 = 30,
    Medium50 = 50,
    Medium60 = 60,
    Medium70 = 70,
    High = 100,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionedPackage {
    pub package_name: String,
    pub version_code: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HealthCheckState {
    Active,
    Inactive,
    Passed,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MonitoredPackage {
    pub(crate) name: Option<String>,
    pub(crate) failure_history: VecDeque<i64>,
    pub(crate) mitigation_calls: VecDeque<i64>,
    pub(crate) health_check_state: HealthCheckState,
    pub(crate) passed_health_check: bool,
    pub(crate) duration_millis: i64,
    pub(crate) health_check_duration_millis: i64,
}

impl MonitoredPackage {
    pub(crate) fn new(name: String, duration_millis: i64) -> Self {
        Self::from_persisted(
            Some(name),
            duration_millis,
            NO_HEALTH_CHECK_TIMEOUT,
            false,
            VecDeque::new(),
        )
    }

    pub(crate) fn from_persisted(
        name: Option<String>,
        duration_millis: i64,
        health_check_duration_millis: i64,
        passed_health_check: bool,
        mitigation_calls: VecDeque<i64>,
    ) -> Self {
        let mut package = Self {
            name,
            failure_history: VecDeque::new(),
            mitigation_calls,
            health_check_state: HealthCheckState::Inactive,
            passed_health_check,
            duration_millis,
            health_check_duration_millis,
        };
        package.update_health_check_state();
        package
    }

    pub(crate) fn on_failure(
        &mut self,
        now: i64,
        failure_duration_millis: i64,
        failure_count: usize,
    ) -> bool {
        self.failure_history.push_back(now);
        while self.failure_history.front().map_or(false, |first| {
            now.saturating_sub(*first) > failure_duration_millis
        }) {
            self.failure_history.pop_front();
        }
        if self.failure_history.len() >= failure_count {
            self.failure_history.clear();
            true
        } else {
            false
        }
    }

    pub(crate) fn note_mitigation_call(&mut self, now: i64) {
        self.mitigation_calls.push_back(now);
    }

    pub(crate) fn mitigation_count(&mut self, now: i64) -> usize {
        while self.mitigation_calls.front().map_or(false, |first| {
            now.saturating_sub(*first) > DEFAULT_DEESCALATION_WINDOW_MILLIS
        }) {
            self.mitigation_calls.pop_front();
        }
        self.mitigation_calls.len()
    }

    pub(crate) fn normalized_mitigation_calls(&self, now: i64) -> VecDeque<i64> {
        self.mitigation_calls
            .iter()
            .map(|call| call.wrapping_sub(now))
            .collect()
    }

    pub(crate) fn set_health_check_active(&mut self, timeout_millis: i64) -> HealthCheckState {
        let timeout_millis = if timeout_millis <= 0 {
            self.duration_millis
        } else {
            timeout_millis
        };
        if self.health_check_state == HealthCheckState::Inactive {
            self.health_check_duration_millis = timeout_millis;
        }
        self.update_health_check_state()
    }

    pub(crate) fn pass_health_check(&mut self) -> HealthCheckState {
        if self.health_check_state != HealthCheckState::Failed {
            self.passed_health_check = true;
        }
        self.update_health_check_state()
    }

    pub(crate) fn handle_elapsed_time(&mut self, elapsed_millis: i64) -> HealthCheckState {
        if elapsed_millis <= 0 {
            return self.health_check_state;
        }
        self.duration_millis = self.duration_millis.saturating_sub(elapsed_millis);
        if self.health_check_state == HealthCheckState::Active {
            self.health_check_duration_millis = self
                .health_check_duration_millis
                .saturating_sub(elapsed_millis);
        }
        self.update_health_check_state()
    }

    pub(crate) fn shortest_schedule_duration(&self) -> i64 {
        let total = positive_or_max(self.duration_millis);
        if self.pending_health_check() {
            total.min(positive_or_max(self.health_check_duration_millis))
        } else {
            total
        }
    }

    pub(crate) fn expired(&self) -> bool {
        self.duration_millis <= 0
    }

    pub(crate) fn pending_health_check(&self) -> bool {
        matches!(
            self.health_check_state,
            HealthCheckState::Active | HealthCheckState::Inactive
        )
    }

    fn update_health_check_state(&mut self) -> HealthCheckState {
        self.health_check_state = if self.passed_health_check {
            HealthCheckState::Passed
        } else if self.health_check_duration_millis <= 0 || self.duration_millis <= 0 {
            HealthCheckState::Failed
        } else if self.health_check_duration_millis == NO_HEALTH_CHECK_TIMEOUT {
            HealthCheckState::Inactive
        } else {
            HealthCheckState::Active
        };
        self.health_check_state
    }
}

fn positive_or_max(value: i64) -> i64 {
    if value > 0 {
        value
    } else {
        i64::MAX
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ObserverRecord {
    pub(crate) name: Option<String>,
    pub(crate) packages: Vec<MonitoredPackage>,
}

impl ObserverRecord {
    pub(crate) fn package(&self, name: &str) -> Option<&MonitoredPackage> {
        self.packages.iter().find(|package| package.name.as_deref() == Some(name))
    }

    pub(crate) fn package_mut(&mut self, name: &str) -> Option<&mut MonitoredPackage> {
        self.packages
            .iter_mut()
            .find(|package| package.name.as_deref() == Some(name))
    }

    pub(crate) fn update_packages(&mut self, packages: Vec<MonitoredPackage>) {
        for package in packages {
            if let Some(existing) = self.packages.iter_mut().find(|existing| existing.name == package.name) {
                // AOSP only resets the total observation window. Explicit-check state is retained.
                existing.duration_millis = package.duration_millis;
            } else {
                self.packages.push(package);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_is_sliding_and_clears_after_trigger() {
        let mut package = MonitoredPackage::new("com.test".to_owned(), 10_000);
        assert!(!package.on_failure(1, 100, 3));
        assert!(!package.on_failure(51, 100, 3));
        assert!(package.on_failure(101, 100, 3));
        assert!(!package.on_failure(102, 100, 3));
    }

    #[test]
    fn failed_health_check_is_final() {
        let mut package = MonitoredPackage::new("com.test".to_owned(), 10);
        package.set_health_check_active(5);
        assert_eq!(package.handle_elapsed_time(5), HealthCheckState::Failed);
        assert_eq!(package.pass_health_check(), HealthCheckState::Failed);
    }

    #[test]
    fn inactive_health_timeout_does_not_tick() {
        let mut package = MonitoredPackage::new("com.test".to_owned(), 10);
        assert_eq!(package.handle_elapsed_time(4), HealthCheckState::Inactive);
        assert_eq!(package.health_check_duration_millis, i64::MAX);
    }
}
