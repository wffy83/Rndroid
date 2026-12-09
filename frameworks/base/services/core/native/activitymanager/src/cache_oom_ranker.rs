// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/CacheOomRanker.java
// Copyright (C) 2020 The Android Open Source Project

//! Original AMS CacheOomRanker. AMS/mProcLock remain held by its OomAdjuster caller.
//!
//! The phenotype monitor protects the original flags and array references. Array storage
//! locks are short Rust borrows, not replacements for AMS/mProcLock or mProfilerLock.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::app_profiler::AppProfiler;
use super::process::{ProcessListAuthority, ProcessRecordReportReference, UNKNOWN_ADJ};
use native_device_config_read::{DeviceConfigInterface, HandlerListener, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use std::cmp::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const NAMESPACE: &str = "activity_manager";
const USE: &str = "use_oom_re_ranking";
const NUMBER: &str = "oom_re_ranking_number_to_re_rank";
const PRESERVE: &str = "oom_re_ranking_preserve_top_n_apps";
const FREQUENT_RSS: &str = "oom_re_ranking_rss_use_frequent_rss";
const RSS_INTERVAL: &str = "oom_re_ranking_rss_update_rate_ms";
const LRU_WEIGHT: &str = "oom_re_ranking_lru_weight";
const USES_WEIGHT: &str = "oom_re_ranking_uses_weight";
const RSS_WEIGHT: &str = "oom_re_ranking_rss_weight";

fn fields<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn status_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}

/// Original ProcessDependencies seam, including the test-only null/empty result.
pub(crate) trait ProcessDependencies: Send + Sync {
    fn get_rss(&self, pid: i32) -> Result<Option<Vec<i64>>, CallbackFailure>;
}

pub(crate) struct NativeProcessDependencies;
impl ProcessDependencies for NativeProcessDependencies {
    fn get_rss(&self, pid: i32) -> Result<Option<Vec<i64>>, CallbackFailure> {
        let values = native_framework::native_process_priority::get_rss(pid);
        let mut result = Vec::new();
        result.try_reserve_exact(values.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend_from_slice(&values);
        Ok(Some(result))
    }
}

#[derive(Clone)]
struct RankedProcessRecord {
    process: Option<ProcessRecordReportReference>,
    score: f32,
}
struct Flags {
    use_re_ranking: bool,
    preserve_top: i32,
    frequent_rss: bool,
    rss_interval: i64,
    lru_weight: f32,
    uses_weight: f32,
    rss_weight: f32,
    positions: Option<Arc<Mutex<Vec<usize>>>>,
    scores: Option<Arc<Mutex<Vec<RankedProcessRecord>>>>,
}
pub(crate) struct CacheOomRanker {
    phenotype: Monitor,
    flags: Mutex<Flags>,
    dependencies: Arc<dyn ProcessDependencies>,
    // Original mOnFlagsChangedListener identity. Only this inward member is weak;
    // DeviceConfig's static table and each posted Executor work retain the live listener.
    listener: Mutex<Option<Weak<HandlerListener>>>,
}
impl CacheOomRanker {
    pub(crate) fn new(dependencies: Arc<dyn ProcessDependencies>) -> Arc<Self> {
        Arc::new(Self {
            phenotype: Monitor::new(),
            flags: Mutex::new(Flags {
                use_re_ranking: false,
                preserve_top: 3,
                frequent_rss: true,
                rss_interval: 10_000,
                lru_weight: 0.35,
                uses_weight: 0.5,
                rss_weight: 0.15,
                positions: None,
                scores: None,
            }),
            dependencies,
            listener: Mutex::new(None),
        })
    }

    /// Called only at original OomAdjuster.initSettings, after CachedAppOptimizer.init.
    pub(crate) fn init(self: &Arc<Self>, source: &SystemServerDeviceConfig,
        executor: HandlerExecutor) -> Result<(), CallbackFailure> {
        let existing = fields(&self.listener).as_ref().and_then(Weak::upgrade);
        let listener = if let Some(existing) = existing { existing } else {
            let owner = Arc::clone(self);
            let source = source.clone();
            let listener: Arc<HandlerListener> = Arc::new(move |properties| {
                owner.on_properties_changed(&source, properties)
            });
            *fields(&self.listener) = Some(Arc::downgrade(&listener));
            listener
        };
        // Registration is not RAII: its static owner keeps the same listener even
        // after this local token is dropped. Do not add an owner->token->owner cycle.
        source.register_handler_namespace_listener(NAMESPACE, executor, listener)
            .map_err(status_failure)?;
        let _phenotype = self.phenotype.enter();
        self.update(source, USE)?;
        self.update(source, NUMBER)?;
        self.update(source, LRU_WEIGHT)?;
        self.update(source, USES_WEIGHT)?;
        self.update(source, RSS_WEIGHT)
    }

    fn on_properties_changed(&self, source: &SystemServerDeviceConfig,
        properties: NativeDeviceConfigProperties) -> Result<(), CallbackFailure> {
        let _phenotype = self.phenotype.enter();
        // Original listener iterates the changed key set but rereads DeviceConfig
        // for each recognized key. Do not consume cached Properties values here.
        for key in properties.properties.keys() { self.update(source, key)?; }
        Ok(())
    }

    // Caller holds the original phenotype monitor, but no Rust field borrow crosses
    // a DeviceConfig call, exception producer, log operation or displaced reference Drop.
    fn update(&self, source: &SystemServerDeviceConfig, key: &str)
        -> Result<(), CallbackFailure> {
        match key {
            USE => {
                let value = source.get_boolean(NAMESPACE, key, false).map_err(status_failure)?;
                fields(&self.flags).use_re_ranking = value;
            }
            NUMBER => {
                let previous = fields(&self.flags).scores.as_ref()
                    .map_or(0, |scores| fields(scores).len());
                let number = source.get_int(NAMESPACE, key, 8).map_err(status_failure)?;
                if previous as i32 != number {
                    if number < 0 {
                        // Original first array allocation throws before either field assignment.
                        // ART's ThrowNegativeArraySizeException(int) uses the signed size text;
                        // the shared original leaf retains its own capture/readout and lifetime.
                        let message: Vec<u16> = number.to_string().to_utf16_vec();
                        return Err(native_throwable_sdk::negative_array_size_message(Some(&message)));
                    }
                    let number = number as usize;
                    let mut scores = Vec::new();
                    scores.try_reserve_exact(number)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    scores.resize_with(number, || RankedProcessRecord { process: None, score: 0.0 });
                    let previous = fields(&self.flags).scores.replace(Arc::new(Mutex::new(scores)));
                    drop(previous);
                    // Original assignment of mScoredProcessRecords precedes allocation
                    // and assignment of mLruPositions; second-allocation failure retains it.
                    let mut positions = Vec::new();
                    positions.try_reserve_exact(number)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    positions.resize(number, 0);
                    let previous = fields(&self.flags).positions
                        .replace(Arc::new(Mutex::new(positions)));
                    drop(previous);
                }
            }
            PRESERVE => {
                let mut value = source.get_int(NAMESPACE, key, 3).map_err(status_failure)?;
                if value < 0 {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "OomAdjuster",
                        &format!("Found negative value for preserveTopNApps, setting to default: {value}"));
                    value = 3;
                }
                fields(&self.flags).preserve_top = value;
            }
            FREQUENT_RSS => {
                let value = source.get_boolean(NAMESPACE, key, true).map_err(status_failure)?;
                fields(&self.flags).frequent_rss = value;
            }
            RSS_INTERVAL => {
                let value = source.get_long(NAMESPACE, key, 10_000).map_err(status_failure)?;
                fields(&self.flags).rss_interval = value;
            }
            LRU_WEIGHT | USES_WEIGHT | RSS_WEIGHT => {
                let default = match key { LRU_WEIGHT => 0.35, USES_WEIGHT => 0.5, _ => 0.15 };
                let value = source.get_float(NAMESPACE, key, default).map_err(status_failure)?;
                let mut flags = fields(&self.flags);
                match key {
                    LRU_WEIGHT => flags.lru_weight = value,
                    USES_WEIGHT => flags.uses_weight = value,
                    _ => flags.rss_weight = value,
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn use_oom_re_ranking(&self) -> bool {
        let _phenotype = self.phenotype.enter();
        fields(&self.flags).use_re_ranking
    }

    pub(crate) fn re_rank_lru_cached_apps(&self, processes: &ProcessListAuthority,
        profiler: &AppProfiler) -> Result<(), CallbackFailure> {
        let (lru_weight, uses_weight, rss_weight, preserve, frequent, interval, positions, scores) = {
            let _phenotype = self.phenotype.enter();
            let flags = fields(&self.flags);
            (flags.lru_weight, flags.uses_weight, flags.rss_weight, flags.preserve_top,
                flags.frequent_rss, flags.rss_interval, flags.positions.clone(), flags.scores.clone())
        };
        // These are aliases to the original array objects, not copies. A live flags
        // update can replace either member without invalidating this invocation's aliases.
        let (Some(positions), Some(scores)) = (positions, scores) else { return Ok(()); };
        let service_start = processes.lru_service_start_for_oom();
        let maximum = fields(&scores).len();
        let mut evaluated = 0;
        let mut ranked = 0;
        while evaluated < service_start && ranked < maximum {
            let process = processes.lru_record_for_oom(evaluated);
            if can_be_re_ranked(&process) {
                let displaced = {
                    let mut scores = fields(&scores);
                    scores[ranked].score = 0.0;
                    scores[ranked].process.replace(process)
                };
                drop(displaced);
                fields(&positions)[ranked] = evaluated;
                ranked += 1;
            }
            evaluated += 1;
        }
        let mut not_ranked = 0;
        while evaluated < service_start && not_ranked < preserve {
            if can_be_re_ranked(&processes.lru_record_for_oom(evaluated)) { not_ranked += 1; }
            evaluated += 1;
        }
        if not_ranked < preserve { ranked = ranked.saturating_sub((preserve - not_ranked) as usize); }
        if frequent {
            let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
            for index in 0..ranked {
                let process = fields(&scores)[index].process.as_ref()
                    .expect("original selected rank entry").clone();
                let (rss, time) = process.cache_oom_ranker_rss();
                if rss != 0 && now.wrapping_sub(time) < interval { continue; }
                let rss = self.dependencies.get_rss(process.pid_for_oom())?;
                if rss.as_ref().map_or(true, Vec::is_empty) {
                    let description = rss.as_ref().map_or_else(|| "null".to_owned(), |rss| format!("{rss:?}"));
                    native_framework::native_log_output::error(
                        native_framework::native_log_output::SYSTEM, "OomAdjuster",
                        &format!("Process.getRss returned bad value, not re-ranking: {description}"));
                    // Original early return does not clear the persistent selected records.
                    return Ok(());
                }
                let rss = rss.expect("checked nonnull RSS")[0];
                process.set_cache_oom_ranker_rss(rss, now);
                process.set_last_profile_rss_for_oom(rss);
            }
        }
        if lru_weight > 0.0 {
            let mut scores = fields(&scores);
            sort_ranked(&mut scores[..ranked], |left, right| record(left).last_activity_time_for_oom()
                .cmp(&record(right).last_activity_time_for_oom()));
            add_to_score(&mut scores, lru_weight);
        }
        if rss_weight > 0.0 {
            if frequent {
                sort_ranked(&mut fields(&scores)[..ranked], |left, right|
                    record(right).cache_oom_ranker_rss().0.cmp(&record(left).cache_oom_ranker_rss().0));
            } else {
                profiler.with_profile_rss_lock(|| {
                    sort_ranked(&mut fields(&scores)[..ranked], |left, right|
                        record(right).last_profile_rss_for_oom().cmp(&record(left).last_profile_rss_for_oom()));
                });
            }
            add_to_score(&mut fields(&scores), rss_weight);
        }
        if uses_weight > 0.0 {
            let mut scores = fields(&scores);
            sort_ranked(&mut scores[..ranked], |left, right| record(left).cache_oom_ranker_use_count()
                .cmp(&record(right).cache_oom_ranker_use_count()));
            add_to_score(&mut scores, uses_weight);
        }
        sort_ranked(&mut fields(&scores)[..ranked], |left, right| java_float_compare(left.score, right.score));
        for index in 0..ranked {
            let position = fields(&positions)[index];
            let process = fields(&scores)[index].process.as_ref()
                .expect("original sorted rank entry").clone();
            processes.replace_lru_record_for_oom(position, &process);
            // Original proc=null is after ArrayList.set, with old references dropped
            // outside Rust storage borrows while the original AMS/mProcLock remain held.
            let previous = fields(&scores)[index].process.take();
            drop(previous);
        }
        Ok(())
    }
}

// Stable ties preserve the previous ranking order. All five comparators still
// read their live ProcessRecords under the caller's original locks.
#[inline(never)]
fn sort_ranked(
    scores: &mut [RankedProcessRecord],
    compare: fn(&RankedProcessRecord, &RankedProcessRecord) -> Ordering,
) {
    scores.sort_by(compare);
}

fn record(value: &RankedProcessRecord) -> &ProcessRecordReportReference {
    value.process.as_ref().expect("original nonnull comparator entry")
}
fn can_be_re_ranked(process: &ProcessRecordReportReference) -> bool {
    !process.is_killed_by_am() && process.application_thread_for_oom().is_some()
        && process.current_oom_adjustment() >= UNKNOWN_ADJ
}
fn add_to_score(scores: &mut [RankedProcessRecord], weight: f32) {
    // Original adds through the full array length, not just the sorted prefix.
    for (index, entry) in scores.iter_mut().enumerate().skip(1) {
        entry.score += index as f32 * weight;
    }
}
fn java_float_compare(left: f32, right: f32) -> Ordering {
    if left < right { return Ordering::Less; }
    if left > right { return Ordering::Greater; }
    let bits = |value: f32| if value.is_nan() { 0x7fc0_0000_u32 } else { value.to_bits() } as i32;
    bits(left).cmp(&bits(right))
}
