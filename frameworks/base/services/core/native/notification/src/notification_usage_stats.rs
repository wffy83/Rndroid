// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/NotificationUsageStats.java
// Copyright (C) 2014 The Android Open Source Project

//! NMS's one NotificationUsageStats monitor and four-hour main-Looper emission.
//!
//! Aggregates stay in this owner: both the global and per-package entries are updated at the
//! original enqueue/post/update/remove callsites. The Handler posts on Context's main Looper;
//! it does not create another statistics thread or a second MetricsLogger/EventLog authority.

use crate::notification_manager_service::notification_record::NotificationRecord;
use crate::notification_manager_service::notification_rate_estimator::RateEstimator;
use crate::notification_manager_service::notification_record::SingleNotificationStats;
use native_framework::native_notification::NotificationLease;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{
    elapsed_realtime_millis, CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler,
};
use native_framework::native_metrics_logger_client::MetricsLogger;
use std::sync::{Arc, Mutex, Weak};

fn metrics_failure(error: native_framework::native_metrics_logger_client::MetricsLogError) -> CallbackFailure {
    unsafe { CallbackFailure::from_uncaught(native_framework::native_metrics_logger_client::into_uncaught(error)) }
}

const DEVICE_GLOBAL_STATS: &str = "__global";
const MSG_EMIT: i32 = 1;
const EMIT_PERIOD_MS: u64 = 4 * 60 * 60 * 1000;
const N: usize = 31;

// The order is AggregatedStats.emit's actual MetricsLogger.count call order, not a sorted map.
const COUNTER_NAMES: [&str; N] = [
    "note_enqueued", "note_post", "note_update", "note_remove", "note_with_people",
    "note_with_stars", "people_cache_hit", "people_cache_miss", "note_blocked",
    "note_suspended", "note_with_actions", "note_private", "note_secret", "note_interupt",
    "note_big_text", "note_big_pic", "note_fg", "note_uij", "note_ongoing", "note_auto",
    "note_large_icon", "note_inbox", "note_media", "note_title", "note_text",
    "note_sub_text", "note_info_text", "note_over_rate", "note_over_alert_rate",
    "note_over_quota", "note_images_removed",
];
const REMOVED: usize = 3;

fn unsupported(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, name))
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct AggregatedStats {
    key: String,
    last_access_time: i64,
    counters: [i32; N],
    previous: [i32; N],
    // Noisy, quiet, final importance each use the original six clamped buckets.
    histograms: [[i32; 6]; 3],
    previous_histograms: [[i32; 6]; 3],
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    enqueue_rate: RateEstimator,
    _retained_last_alert_millis: i64,
    num_undecorated_remote_views: i32,
}
impl AggregatedStats {
    fn new(key: String, now: i64) -> Self {
        Self { key, last_access_time: now, counters: [0; N], previous: [0; N],
            histograms: [[0; 6]; 3], previous_histograms: [[0; 6]; 3],
            enqueue_rate: RateEstimator::new(), _retained_last_alert_millis: 0,
            num_undecorated_remote_views: 0 }
    }
    fn increment(&mut self, index: usize) {
        self.counters[index] = self.counters[index].wrapping_add(1);
    }

    fn count_api_use(&mut self, notification: &NotificationLease, record: &NotificationRecord)
        -> Result<(), CallbackFailure> {
        if notification.has_actions_array() { self.increment(10); }
        if notification.flags() & 0x40 != 0 { self.increment(16); }
        if notification.flags() & 0x8000 != 0 { self.increment(17); }
        if notification.flags() & 0x2 != 0 { self.increment(18); }
        if notification.flags() & 0x10 != 0 { self.increment(19); }
        if notification.defaults() & 0x3 != 0 || notification.has_legacy_sound()
            || notification.has_legacy_vibration() { self.increment(13); }
        if notification.visibility() == 0 { self.increment(11); }
        if notification.visibility() == -1 { self.increment(12); }
        let requested = record.usage_stats._retained_requested_importance.clamp(0, 5) as usize;
        let actual = record.importance.clamp(0, 5) as usize;
        let noisy = if record.usage_stats._retained_is_noisy { 0 } else { 1 };
        self.histograms[noisy][requested] = self.histograms[noisy][requested].wrapping_add(1);
        self.histograms[2][actual] = self.histograms[2][actual].wrapping_add(1);

        // Original extras reads follow the flags/importance mutations above. A later payload
        // error must not roll back the already-counted API use.
        let keys = notification.extras_usage_keys().map_err(CallbackFailure::new)?;
        for (bit, index) in [(1 << 2, 14), (1 << 3, 15), (1 << 4, 20),
            (1 << 5, 21), (1 << 8, 22)] {
            if keys & bit != 0 { self.increment(index); }
        }
        if keys & 1 != 0 && notification.content_title().as_ref().map_or(false, |title| !title.is_empty()) {
            self.increment(23);
        }
        if keys & (1 << 1) != 0 && notification.snapshot().content_text.as_ref().map_or(false, |text| !text.is_empty()) {
            self.increment(24);
        }
        if keys & ((1 << 6) | (1 << 7)) != 0 {
            return Err(unsupported("NotificationUsageStats actual subtext/info CharSequence value is unpaired"));
        }
        Ok(())
    }
    fn emit(&mut self) -> Result<(), CallbackFailure> {
        for (index, name) in COUNTER_NAMES.iter().enumerate() {
            let difference = self.counters[index].wrapping_sub(self.previous[index]);
            if difference > 0 { MetricsLogger::count(name, difference).map_err(metrics_failure)?; }
        }
        for (histogram, prefix) in ["note_imp_noisy_", "note_imp_quiet_", "note_importance_"]
            .into_iter().enumerate() {
            for (bucket, suffix) in ["none", "min", "low", "default", "high", "max"]
                .into_iter().enumerate() {
                let difference = self.histograms[histogram][bucket]
                    .wrapping_sub(self.previous_histograms[histogram][bucket]);
                if difference > 0 {
                    MetricsLogger::count(&format!("{prefix}{suffix}"), difference)
                        .map_err(metrics_failure)?;
                }
            }
        }
        self.previous = self.counters;
        self.previous_histograms = self.histograms;
        Ok(())
    }
}

struct State { stats: Vec<AggregatedStats>, last_emit_time: i64 }
impl State {
    fn index_or_create(&mut self, key: &str) -> usize {
        let index = match self.stats.iter().position(|entry| entry.key == key) {
            Some(index) => index,
            None => {
                self.stats.push(AggregatedStats::new(
                    key.to_owned(), elapsed_realtime_millis() as i64));
                self.stats.len() - 1
            }
        };
        self.stats[index].last_access_time = elapsed_realtime_millis() as i64;
        index
    }
    fn both(&mut self, package: &str, mut f: impl FnMut(&mut AggregatedStats)) {
        // getAggregatedStatsLocked obtains both array entries before its caller's loop.
        let global = self.index_or_create(DEVICE_GLOBAL_STATS);
        let app = self.index_or_create(package);
        f(&mut self.stats[global]);
        f(&mut self.stats[app]);
    }
}

struct EmitDispatch(Weak<NotificationUsageStats>);
impl TypedEventDispatcher<()> for EmitDispatch {
    fn dispatch(&self, event: ()) { self.try_dispatch(event).expect("NotificationUsageStats emit failed"); }
    fn try_dispatch(&self, (): ()) -> Result<(), CallbackFailure> {
        self.0.upgrade().ok_or_else(|| unsupported("NotificationUsageStats released before MSG_EMIT"))?.emit()
    }
}

/// One original NotificationUsageStats instance, retained by NMS after onStart init.
pub(in crate::notification_manager_service) struct NotificationUsageStats {
    _context: NativeApplicationContext,
    state: Mutex<State>,
    handler: TypedHandler<()>,
}
impl NotificationUsageStats {
    pub(in crate::notification_manager_service) fn register_blocked(&self, package: &str) {
        lock(&self.state).both(package, |entry| entry.increment(8));
    }
    pub(in crate::notification_manager_service) fn register_suspended_by_admin(&self, package: &str) {
        lock(&self.state).both(package, |entry| entry.increment(9));
    }
    pub(in crate::notification_manager_service) fn register_enqueued_by_app(&self, package: &str) {
        lock(&self.state).both(package, |entry| entry.increment(0));
    }

    pub(in crate::notification_manager_service) fn register_posted_by_app(&self, record: &mut NotificationRecord)
        -> Result<(), CallbackFailure> {
        let now = elapsed_realtime_millis() as i64;
        record.usage_stats.posttime_elapsed_ms = now;
        let package = lock(&record.sbn).package_name.clone();
        let mut state = lock(&self.state);
        let global = state.index_or_create(DEVICE_GLOBAL_STATS);
        let app = state.index_or_create(&package);
        for index in [global, app] {
            let entry = &mut state.stats[index];
            entry.increment(1);
            entry.enqueue_rate.update(now);
            let notification = lock(&record.sbn).notification.clone();
            entry.count_api_use(&notification, record)?;
            if notification.has_undecorated_remote_view().map_err(CallbackFailure::new)? {
                entry.num_undecorated_remote_views = entry.num_undecorated_remote_views.wrapping_add(1);
            }
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn register_updated_by_app(&self, record: &mut NotificationRecord,
        previous: Option<&SingleNotificationStats>) -> Result<(), CallbackFailure> {
        if let Some(previous) = previous {
            record.usage_stats.update_from(previous);
        }
        let package = lock(&record.sbn).package_name.clone();
        let mut state = lock(&self.state);
        let global = state.index_or_create(DEVICE_GLOBAL_STATS);
        let app = state.index_or_create(&package);
        for index in [global, app] {
            let entry = &mut state.stats[index];
            entry.increment(2);
            entry.enqueue_rate.update(elapsed_realtime_millis() as i64);
            let notification = lock(&record.sbn).notification.clone();
            entry.count_api_use(&notification, record)?;
        }
        Ok(())
    }
    /// Original constructor samples elapsed realtime, creates a Handler on Context's main
    /// Looper, then schedules its first MSG_EMIT for four hours later.
    pub(in crate::notification_manager_service) fn new(context: NativeApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let now = elapsed_realtime_millis() as i64;
        let main = Looper::main_handler().ok_or_else(|| {
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("Context.getMainLooper()"),
                ),
            )
        })?;
        let usage = Arc::new_cyclic(|weak| Self {
            _context: context, state: Mutex::new(State { stats: Vec::new(), last_emit_time: now }),
            handler: main.typed(Arc::new(EmitDispatch(weak.clone()))),
        });
        usage.schedule_emit()?;
        Ok(usage)
    }
    fn schedule_emit(&self) -> Result<(), CallbackFailure> {
        match self.handler.send_delayed((), EMIT_PERIOD_MS,
            MessageOptions { what: MSG_EMIT, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::notification_manager_service) fn register_removed_by_app(&self, record: &mut NotificationRecord) {
        record.usage_stats.on_removed();
        let package = lock(&record.sbn).package_name.clone();
        lock(&self.state).both(&package, |entry| entry.increment(REMOVED));
    }

    pub(in crate::notification_manager_service) fn register_people_affinity(&self, record: &NotificationRecord,
        valid: bool, starred: bool, cached: bool) {
        let package = lock(&record.sbn).package_name.clone();
        lock(&self.state).both(&package, |entry| {
            if valid { entry.increment(4); }
            if starred { entry.increment(5); }
            entry.increment(if cached { 6 } else { 7 });
        });
    }
    fn emit(&self) -> Result<(), CallbackFailure> {
        let mut state = lock(&self.state);
        let global = state.index_or_create(DEVICE_GLOBAL_STATS);
        state.stats[global].emit()?;
        self.handler.handler().remove_messages(MSG_EMIT);
        self.schedule_emit()?;
        let previous_emit = state.last_emit_time;
        state.stats.retain(|entry| entry.last_access_time >= previous_emit);
        state.last_emit_time = elapsed_realtime_millis() as i64;
        Ok(())
    }
}
