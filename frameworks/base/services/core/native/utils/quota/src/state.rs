// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CountQuotaTracker's mLock-protected UPTC event and execution-stat state.

use crate::native_count_quota_tracker::{Categorizer, Category, QuotaError};
use std::collections::{HashMap, VecDeque};

pub(crate) const MIN_WINDOW_SIZE_MS: i64 = 20_000;
pub(crate) const MAX_WINDOW_SIZE_MS: i64 = 30 * 24 * 60 * 60_000;
const CLEANUP_SPACING_MS: i64 = 10 * 60_000;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Uptc {
    pub user_id: i32,
    pub package: String,
    pub tag: Option<String>,
}
impl Uptc {
    pub fn new(user_id: i32, package: &str, tag: Option<&str>) -> Self {
        Self { user_id, package: package.to_owned(), tag: tag.map(str::to_owned) }
    }
    pub fn display(&self) -> String {
        format!("<{}>{}{}", self.user_id, self.package,
            self.tag.as_deref().map_or(String::new(), |tag| format!("::{tag}")))
    }
}

#[derive(Clone, Copy, Default)]
struct ExecutionStats {
    expiration_time_elapsed: i64,
    window_size_ms: i64,
    count_limit: i32,
    count_in_window: i32,
}

pub(crate) struct NoteEffect {
    pub within_quota: bool,
    pub status_changed: bool,
    pub cleanup_at: Option<i64>,
    pub high_watermark: Option<i32>,
}

pub(crate) struct State {
    pub enabled: bool,
    pub global_quota_free: bool,
    pub free_quota: HashMap<(i32, String), bool>,
    limits: HashMap<Category, (i32, i64)>,
    max_period_ms: i64,
    events: HashMap<Uptc, VecDeque<i64>>,
    stats: HashMap<Uptc, ExecutionStats>,
    next_cleanup_elapsed: i64,
}

impl Default for State {
    fn default() -> Self {
        Self { enabled: true, global_quota_free: false, free_quota: HashMap::new(),
            limits: HashMap::new(), max_period_ms: 0, events: HashMap::new(),
            stats: HashMap::new(), next_cleanup_elapsed: 0 }
    }
}

impl State {
    pub fn clear(&mut self) {
        self.free_quota.clear();
        self.stats.clear();
        self.events.clear();
        // CountQuotaTracker does not reset mNextCleanupTimeElapsed or cancel its cleanup
        // listener here; an already queued cleanup alarm may still arrive later.
    }

    pub fn remove_app(&mut self, user_id: i32, package: &str) {
        self.free_quota.remove(&(user_id, package.to_owned()));
        self.events.retain(|key, _| key.user_id != user_id || key.package != package);
        self.stats.retain(|key, _| key.user_id != user_id || key.package != package);
    }

    pub fn remove_user(&mut self, user_id: i32) {
        self.free_quota.retain(|(user, _), _| *user != user_id);
        self.events.retain(|key, _| key.user_id != user_id);
        self.stats.retain(|key, _| key.user_id != user_id);
    }

    pub fn set_count_limit(&mut self, category: Category, limit: i32, window_ms: i64,
        now: i64) -> Result<bool, QuotaError> {
        if limit < 0 || window_ms < 0 { return Err(QuotaError::NegativeLimitOrWindow); }
        let window_ms = window_ms.clamp(MIN_WINDOW_SIZE_MS, MAX_WINDOW_SIZE_MS);
        let old = self.limits.insert(category, (limit, window_ms));
        if old == Some((limit, window_ms)) { return Ok(false); }
        self.max_period_ms = self.limits.values().map(|(_, window)| *window).max().unwrap_or(0);
        for stats in self.stats.values_mut() { stats.expiration_time_elapsed = now; }
        Ok(true)
    }

    pub fn limit(&self, category: &Category) -> Result<i32, QuotaError> {
        self.limits.get(category).map(|(limit, _)| *limit)
            .ok_or_else(|| QuotaError::UndefinedCategory(category.clone()))
    }

    pub fn window(&self, category: &Category) -> Result<i64, QuotaError> {
        self.limits.get(category).map(|(_, window)| *window)
            .ok_or_else(|| QuotaError::UndefinedCategory(category.clone()))
    }

    fn is_free(&self, key: &Uptc) -> bool {
        self.global_quota_free || self.free_quota.get(&(key.user_id, key.package.clone()))
            .copied().unwrap_or(false)
    }

    fn execution_stats(&mut self, key: &Uptc, category: &Category, now: i64,
        refresh: bool) -> ExecutionStats {
        let mut stats = self.stats.get(key).copied().unwrap_or_default();
        if refresh {
            let (limit, window) = self.limits.get(category).copied()
                .unwrap_or((i32::MAX, i64::MAX));
            if stats.expiration_time_elapsed <= now || stats.window_size_ms != window
                || stats.count_limit != limit {
                stats.window_size_ms = window;
                stats.count_limit = limit;
                stats.count_in_window = 0;
                stats.expiration_time_elapsed = now.wrapping_add(self.max_period_ms);
                if let Some(events) = self.events.get(key) {
                    let mut empty_time = i64::MAX.wrapping_sub(now);
                    let window_start = now.wrapping_sub(window);
                    for &event_time in events.iter().rev() {
                        if event_time < window_start { break; }
                        stats.count_in_window = stats.count_in_window.wrapping_add(1);
                        empty_time = empty_time.min(event_time.wrapping_sub(window_start));
                    }
                    stats.expiration_time_elapsed = now.wrapping_add(empty_time);
                }
            }
        }
        self.stats.insert(key.clone(), stats);
        stats
    }

    pub fn is_within_quota(&mut self, key: &Uptc, categorizer: &dyn Categorizer,
        now: i64) -> bool {
        if !self.enabled || self.is_free(key) { return true; }
        let category = categorizer.get_category(key.user_id, &key.package, key.tag.as_deref());
        let stats = self.execution_stats(key, &category, now, true);
        stats.count_in_window < stats.count_limit
    }

    pub fn note_event(&mut self, key: &Uptc, categorizer: &dyn Categorizer,
        now: i64) -> NoteEffect {
        if !self.enabled || self.is_free(key) {
            return NoteEffect { within_quota: true, status_changed: false,
                cleanup_at: None, high_watermark: None };
        }
        self.events.entry(key.clone()).or_default().push_back(now);
        // The original appends first, refreshes cached stats second, then increments the
        // count. Keep this order even when a stale cache recomputation sees the new event.
        let category = categorizer.get_category(key.user_id, &key.package, key.tag.as_deref());
        let mut stats = self.execution_stats(key, &category, now, true);
        stats.count_in_window = stats.count_in_window.wrapping_add(1);
        stats.expiration_time_elapsed = stats.expiration_time_elapsed
            .min(now.wrapping_add(stats.window_size_ms));
        let status_changed = stats.count_in_window == stats.count_limit;
        if status_changed {
            let window_edge = now.wrapping_sub(stats.window_size_ms);
            if let Some(times) = self.events.get_mut(key) {
                while times.front().map_or(false, |time| *time < window_edge) {
                    times.pop_front();
                }
            }
        }
        let high_watermark = if stats.count_limit > 9
            && stats.count_in_window == stats.count_limit.wrapping_mul(4) / 5 {
            Some(stats.count_limit)
        } else { None };
        self.stats.insert(key.clone(), stats);
        let cleanup_at = self.maybe_cleanup_alarm(now);
        NoteEffect { within_quota: stats.count_in_window < stats.count_limit,
            status_changed, cleanup_at, high_watermark }
    }

    fn maybe_cleanup_alarm(&mut self, now: i64) -> Option<i64> {
        if self.next_cleanup_elapsed > now { return None; }
        let earliest = self.events.values().filter_map(|events| events.front()).copied().min()?;
        let mut next = earliest.wrapping_add(self.max_period_ms);
        if next.wrapping_sub(self.next_cleanup_elapsed) <= CLEANUP_SPACING_MS {
            next = next.wrapping_add(CLEANUP_SPACING_MS);
        }
        self.next_cleanup_elapsed = next;
        Some(next)
    }

    pub fn cleanup_events(&mut self, now: i64) -> Option<i64> {
        let edge = now.wrapping_sub(self.max_period_ms);
        for times in self.events.values_mut() {
            while times.front().map_or(false, |time| *time <= edge) {
                times.pop_front();
            }
        }
        self.maybe_cleanup_alarm(now)
    }

}
