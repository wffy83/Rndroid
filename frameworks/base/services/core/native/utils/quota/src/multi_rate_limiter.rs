// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/utils/quota/MultiRateLimiter.java
// Copyright (C) 2020 The Android Open Source Project

//! Original MultiRateLimiter: independent count trackers under one outer monitor.

use crate::native_count_quota_tracker::{Categorizer, Category, CountQuotaTracker, QuotaBootState, QuotaError};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeSystemActivityThread};
use native_monitor_client::Monitor;
use std::sync::Arc;

/// The original array of tracker references, not a merged counter or a copied quota store.
pub struct MultiRateLimiter {
    monitor: Monitor,
    trackers: Vec<Arc<CountQuotaTracker>>,
}

impl MultiRateLimiter {
    /// Counts the event in every tracker in builder insertion order, stopping on failure.
    pub fn note_event(&self, user_id: i32, package: &str, tag: Option<&str>)
        -> Result<(), QuotaError> {
        let _guard = self.monitor.enter();
        for tracker in &self.trackers {
            tracker.note_event(user_id, package, tag)?;
        }
        Ok(())
    }

    /// Returns at the first exhausted tracker, as the original ordered loop does.
    pub fn is_within_quota(&self, user_id: i32, package: &str, tag: Option<&str>)
        -> Result<bool, QuotaError> {
        let _guard = self.monitor.enter();
        for tracker in &self.trackers {
            if !tracker.is_within_quota(user_id, package, tag)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Clears only this application's saved events, free flags and in-quota alarms.
    pub fn clear(&self, user_id: i32, package: &str) {
        let _guard = self.monitor.enter();
        for tracker in &self.trackers {
            // MultiRateLimiter calls onAppRemovedLocked directly under its own monitor;
            // do not invent another CountQuotaTracker monitor around that original call.
            tracker.on_app_removed_locked(user_id, package);
        }
    }
}

/// Original Builder. Each add constructs its tracker before setting a limit or appending it.
pub struct MultiRateLimiterBuilder {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    boot_state: Arc<dyn QuotaBootState>,
    categorizer: Arc<dyn Categorizer>,
    category: Category,
    trackers: Vec<Arc<CountQuotaTracker>>,
}

impl MultiRateLimiterBuilder {
    /// Retains the original Context and live shared runtime dependencies; creates no tracker.
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>, boot_state: Arc<dyn QuotaBootState>)
        -> Self {
        let category = Category::new("SINGLE");
        let single = category.clone();
        let categorizer: Arc<dyn Categorizer> = Arc::new(
            move |_user: i32, _package: &str, _tag: Option<&str>| single.clone());
        Self { context, activity_thread, boot_state, categorizer, category,
            trackers: Vec::new() }
    }

    /// Adds the original limit after Duration.toMillis evaluation at the caller.
    /// Failed construction or setCountLimit does not append or roll back registered callbacks.
    pub fn add_rate_limit(&mut self, limit: i32, window_ms: i64)
        -> Result<&mut Self, QuotaError> {
        let tracker = CountQuotaTracker::new(self.context.clone(), self.activity_thread.clone(),
            self.categorizer.clone(), self.boot_state.clone())?;
        tracker.set_count_limit(self.category.clone(), limit, window_ms)?;
        self.trackers.push(tracker);
        Ok(self)
    }

    /// Snapshots the reference array. Reusing the Builder shares trackers, not outer locks;
    /// later additions to the Builder do not alter an already built limiter.
    pub fn build(&self) -> MultiRateLimiter {
        MultiRateLimiter { monitor: Monitor::new(), trackers: self.trackers.clone() }
    }
}
