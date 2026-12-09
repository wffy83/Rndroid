// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserUsageStatsService's current-interval selection and UsageStats query ordering.
//! The enclosing UsageStatsService still owns user unlock, time correction, events, and
//! the monitor; this value state is not independently published or threaded.
#![allow(dead_code)]

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ce_database::CeDatabase, ce_proto_v5::IntervalPackages, proto::Event, Result,
    TIME_CHANGE_THRESHOLD_MILLIS};
use native_configuration::Configuration;
use native_usage_stats_value_client::UsageStatsValue;
use native_system_clock_client::elapsed_realtime;
use native_system_time::current_time_millis;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

// UnixCalendar's fixed constants, not civil-month/calendar-year arithmetic.
const DAY: i64 = 24 * 60 * 60 * 1000;
const LENGTHS: [i64; 4] = [DAY, 7 * DAY, 30 * DAY, 365 * DAY];
const INTERVAL_BEST: i32 = 4;

pub(in crate::native_usage_stats_service) struct CurrentIntervals {
    pub values: [IntervalPackages; 4],
    pub rollover_deadline: i64,
    /// The original `loadActiveStats` invokes `onStatsReloaded` when any latest
    /// interval is null, after selecting all four current intervals.
    pub reloaded: bool,
}

/// The sole UserUsageStatsService state stored as a nullable value in
/// UsageStatsService.mUserState. Its database and current four intervals are never copied into
/// the service or CacheQuota consumer. Every method is entered under the parent mLock.
pub(in crate::native_usage_stats_service) struct CeUser {
    database: CeDatabase,
    current: CurrentIntervals,
    real_time_snapshot: i64,
    system_time_snapshot: i64,
    stats_changed: bool,
    cached_early_events: Vec<CachedEarlyEvents>,
    last_backgrounded_package: Option<String>,
}

#[derive(Clone)]
pub(in crate::native_usage_stats_service) struct EarlyEvent {
    pub package: String,
    pub timestamp: i64,
    pub kind: i32,
}
struct CachedEarlyEvents {
    package: String,
    kind: i32,
    search_begin: i64,
    event_time: i64,
    events: Option<Vec<EarlyEvent>>,
}

impl CeUser {
    /// Original reportEvent's shared default arm, including standby-bucket and notification
    /// records. Special activity/configuration/tracker/component cases stay with their own
    /// original switch arms; unpaired specialized payload/accounting is rejected by the caller.
    pub(in crate::native_usage_stats_service) fn report_default_event(&mut self, event: &mut Event,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_stats_updated: impl FnMut() -> Result<()>) -> Result<bool> {
        self.check_and_get_time(&mut on_stats_reloaded)?;
        event.elapsed = event.elapsed.wrapping_sub(self.real_time_snapshot).max(0)
            .wrapping_add(self.system_time_snapshot);
        if event.elapsed >= self.current.rollover_deadline {
            self.rollover_stats(event.elapsed, &mut on_stats_reloaded, &mut on_stats_updated)?;
        }
        if !matches!(event.kind, 6 | 25 | 26) { self.current.values[0].add_event(event); }
        for interval in &mut self.current.values {
            match event.kind {
                3 => interval.update_rollover(&event.package, event.class_name.as_deref(),
                    event.elapsed, event.kind, event.instance_id, &self.database.mappings),
                25 | 26 => interval.flush_usage(event.elapsed),
                _ => interval.update_passive_event(&event.package, event.elapsed,
                    &self.database.mappings),
            }
        }
        let notify = !self.stats_changed;
        self.stats_changed = true;
        Ok(notify)
    }

    pub(in crate::native_usage_stats_service) fn user_stopped(&mut self) -> Result<()> {
        self.persist_active_stats()?;
        self.cached_early_events.clear();
        Ok(())
    }

    pub(in crate::native_usage_stats_service) fn report_activity(&mut self, event: &mut Event,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_stats_updated: impl FnMut() -> Result<()>) -> Result<bool> {
        self.check_and_get_time(&mut on_stats_reloaded)?;
        event.elapsed = event.elapsed.wrapping_sub(self.real_time_snapshot).max(0)
            .wrapping_add(self.system_time_snapshot);
        if event.elapsed >= self.current.rollover_deadline {
            self.rollover_stats(event.elapsed, &mut on_stats_reloaded, &mut on_stats_updated)?;
        }
        self.current.values[0].add_event(event);
        let increment_launch = event.kind == 1
            && self.last_backgrounded_package.as_deref() != Some(event.package.as_str());
        if event.kind == 2 { self.last_backgrounded_package = Some(event.package.clone()); }
        for interval in &mut self.current.values {
            interval.update_activity(event, &self.database.mappings, increment_launch);
        }
        let notify = !self.stats_changed;
        self.stats_changed = true;
        Ok(notify)
    }

    /// SCREEN_INTERACTIVE/NON_INTERACTIVE and KEYGUARD_SHOWN/HIDDEN retain the daily
    /// event and switch the corresponding EventTracker pair in every current interval.
    /// Unlike UsageStats.update, these cases do not create or touch package UsageStats.
    pub(in crate::native_usage_stats_service) fn report_device_state(&mut self, event: &mut Event,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_stats_updated: impl FnMut() -> Result<()>) -> Result<bool> {
        self.check_and_get_time(&mut on_stats_reloaded)?;
        event.elapsed = event.elapsed.wrapping_sub(self.real_time_snapshot).max(0)
            .wrapping_add(self.system_time_snapshot);
        if event.elapsed >= self.current.rollover_deadline {
            self.rollover_stats(event.elapsed, &mut on_stats_reloaded, &mut on_stats_updated)?;
        }
        self.current.values[0].add_event(event);
        for interval in &mut self.current.values {
            interval.update_device_state(event.kind, event.elapsed);
        }
        let notify = !self.stats_changed;
        self.stats_changed = true;
        Ok(notify)
    }

    /// The two private earliest-event queries share the original daily StatCombiner.
    /// Only fields read by UsageStatsService's launch-time consumer are projected here.
    pub(in crate::native_usage_stats_service) fn query_earliest_events(&mut self, mut begin: i64, end: i64,
        package: Option<&str>, kind: i32, on_stats_reloaded: impl FnOnce() -> Result<()>)
        -> Result<Option<Vec<EarlyEvent>>> {
        let now = self.check_and_get_time(on_stats_reloaded)?;
        if begin > now || begin >= end { return Ok(None); }
        let cache_index = if let Some(package) = package {
            let index = if let Some(index) = self.cached_early_events.iter()
                .position(|entry| entry.kind == kind && entry.package == package) {
                let cached = &mut self.cached_early_events[index];
                if cached.search_begin <= begin && begin <= cached.event_time {
                    let matched = cached.events.as_ref().and_then(|events| events.last())
                        .map_or(false, |event| event.kind == kind);
                    if !matched && cached.event_time < end {
                        begin = now.min(cached.event_time);
                    } else if cached.event_time <= end {
                        return Ok(cached.events.clone());
                    } else { return Ok(None); }
                } else { cached.search_begin = begin; }
                index
            } else {
                self.cached_early_events.push(CachedEarlyEvents { package: package.to_owned(),
                    kind, search_begin: begin, event_time: 0, events: None });
                self.cached_early_events.len() - 1
            };
            Some(index)
        } else { None };
        let mut names = std::collections::BTreeSet::new();
        let mut success = std::collections::BTreeSet::new();
        let tokens = &self.database.mappings;
        let mut combine = |stats: &IntervalPackages, results: &mut Vec<EarlyEvent>| {
            for event in stats.events.iter().filter(|event| event.timestamp >= begin) {
                if event.timestamp >= end { return false; }
                let name = event.package_name.as_deref()
                    .or_else(|| tokens.package(event.package_token));
                let Some(name) = name else { continue; };
                if let Some(package) = package {
                    if name != package { continue; }
                    if event.event_type == kind {
                        results.push(EarlyEvent { package: name.to_owned(),
                            timestamp: event.timestamp, kind: event.event_type });
                        return false;
                    }
                    if results.is_empty() {
                        results.push(EarlyEvent { package: name.to_owned(),
                            timestamp: event.timestamp, kind: event.event_type });
                    }
                } else {
                    if success.contains(name) { continue; }
                    let first = names.insert(name.to_owned());
                    if event.event_type == kind || first {
                        results.push(EarlyEvent { package: name.to_owned(),
                            timestamp: event.timestamp, kind: event.event_type });
                    }
                    if event.event_type == kind { success.insert(name.to_owned()); }
                }
            }
            true
        };
        let active = &self.current.values[0];
        let mut results = if begin >= active.end_time { None } else {
            self.database.query_disk_stats(0, begin, active.begin_time.min(end),
                |stats, results| combine(&stats, results))?
        };
        if begin < active.end_time && end > active.begin_time {
            combine(active, results.get_or_insert_with(Vec::new));
        }
        let result = results.filter(|events| !events.is_empty());
        if let Some(index) = cache_index {
            let cached = &mut self.cached_early_events[index];
            cached.event_time = result.as_ref().and_then(|events| events.last())
                .map_or(now.min(end), |event| event.timestamp);
            cached.events = result.clone();
        }
        Ok(result)
    }

    /// UserUsageStatsService.reportEvent(CONFIGURATION_CHANGE): use this user's independent
    /// clock snapshots, write the daily EventList delta, then update all four IntervalStats
    /// from the same full Configuration object before notifying the parent once.
    pub(in crate::native_usage_stats_service) fn report_configuration_change(&mut self, event: &mut Event,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_stats_updated: impl FnMut() -> Result<()>) -> Result<bool> {
        self.check_and_get_time(&mut on_stats_reloaded)?;
        event.elapsed = event.elapsed.wrapping_sub(self.real_time_snapshot).max(0)
            .wrapping_add(self.system_time_snapshot);
        if event.elapsed >= self.current.rollover_deadline {
            self.rollover_stats(event.elapsed, &mut on_stats_reloaded, &mut on_stats_updated)?;
        }
        let full = event.configuration.as_ref().ok_or_else(|| super::unfinished(
            "CONFIGURATION_CHANGE without Configuration after pending-event decode"))?;
        let full = Arc::new(Mutex::new(full.clone()));
        if let Some(active) = &self.current.values[0].active_configuration {
            let previous = active.lock().unwrap_or_else(PoisonError::into_inner);
            let next = full.lock().unwrap_or_else(PoisonError::into_inner);
            event.configuration = Some(Configuration::generate_delta(&previous, &next));
        }
        self.current.values[0].add_configuration_event(event.elapsed,
            event.configuration.as_ref().expect("configuration retained").clone());
        for interval in &mut self.current.values {
            interval.update_configuration_stats(&full, event.elapsed)?;
        }
        let notify = !self.stats_changed;
        self.stats_changed = true;
        Ok(notify)
    }

    /// Replayed or live APP_COMPONENT_USED reaches all four IntervalStats but never enters
    /// the daily EventList. A true return is the one-time `notifyStatsChanged` callback edge;
    /// the caller posts H.MSG_FLUSH_TO_DISK while retaining its original mLock monitor.
    pub(in crate::native_usage_stats_service) fn report_component_used(&mut self, package: &str, wall_time: i64,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_stats_updated: impl FnMut() -> Result<()>)
        -> Result<bool> {
        if wall_time >= self.current.rollover_deadline {
            self.rollover_stats(wall_time, &mut on_stats_reloaded, &mut on_stats_updated)?;
        }
        for interval in &mut self.current.values {
            interval.update_component_used(package, wall_time, &self.database.mappings);
        }
        let notify = !self.stats_changed;
        self.stats_changed = true;
        Ok(notify)
    }

    /// The original `UserUsageStatsService` constructor captures both clocks before `init`.
    /// `init` reads mappings, initializes the database, selects all four current intervals,
    /// synchronously notifies a reload, appends shutdown/startup events, then notifies a new
    /// build update. The two callbacks are the same parent UsageStatsService listener and may
    /// enter AppStandby while the parent's mLock is held.
    pub(in crate::native_usage_stats_service) fn initialize(directory: PathBuf, user: i32, now: i64,
        _installed: Option<&HashMap<String, i64>>, delete_obsolete: bool,
        mut on_stats_reloaded: impl FnMut() -> Result<()>,
        mut on_new_update: impl FnMut(i32) -> Result<()>) -> Result<Self> {
        let real_time_snapshot = elapsed_realtime();
        let system_time_snapshot = current_time_millis();
        let mut database = CeDatabase::new(directory)?;
        database.read_mappings()?;
        if user != 0 && delete_obsolete {
            return Err(super::unfinished(
                "UserUsageStatsService.updatePackageMappingsLocked for non-system user"));
        }
        database.init_v5(now)?;
        if database.upgrade_performed {
            return Err(super::unfinished(
                "UsageStatsDatabase.prunePackagesDataOnUpgrade"));
        }
        let mut current = load_current_intervals(&database, now)?;
        if current.reloaded { on_stats_reloaded()?; }
        let daily = &mut current.values[0];
        let shutdown_time = daily.last_time_saved.max(daily.end_time);
        daily.add_device_event(26, shutdown_time);
        daily.add_device_event(27, current_time_millis());
        if database.new_update { on_new_update(user)?; }
        Ok(Self::from_initialized(database, current, real_time_snapshot,
            system_time_snapshot))
    }

    pub(in crate::native_usage_stats_service) fn from_initialized(database: CeDatabase, current: CurrentIntervals,
        real_time_snapshot: i64, system_time_snapshot: i64) -> Self {
        Self { database, current, real_time_snapshot,
            system_time_snapshot, stats_changed: false,
            cached_early_events: Vec::new(), last_backgrounded_package: None }
    }

    /// `persistActiveStats` only enters the write sequence after notifyStatsChanged.
    /// Its IOException catch keeps mStatsChanged true for a later retry; other Throwables
    /// propagate. The database owns token ordering and each AtomicFile's partial failure.
    pub(in crate::native_usage_stats_service) fn persist_active_stats(&mut self) -> Result<()> {
        if !self.stats_changed { return Ok(()); }
        native_log_output::info(native_log_output::SYSTEM, "UserUsageStatsService",
            "Flushing usage stats to disk");
        let persist = (|| -> Result<()> {
            self.database.obfuscate_current_stats(&mut self.current.values);
            self.database.write_mappings()?;
            for interval in 0..self.current.values.len() {
                self.database.put_obfuscated_interval(interval,
                    &mut self.current.values[interval])?;
            }
            self.stats_changed = false;
            Ok(())
        })();
        match persist {
            Err(cause) if super::ce_migration::is_io_error(cause.as_ref()) => {
                let original = super::callback_failure(cause);
                let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&original) else {
                    // The actual IOException fact alone does not supply a stack/cause printer.
                    // Do not replace an unavailable original Throwable with Rust Display text.
                    return Err(original.into());
                };
                let tag: Vec<u16> = "UserUsageStatsService".to_utf16_vec();
                let message: Vec<u16> = "Failed to persist active stats".to_utf16_vec();
                unsafe { native_framework::native_log_output::write_exception_utf16(native_log_output::SYSTEM,
                    6, &tag, &message, readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(())
            }
            other => other,
        }
    }

    /// Original rolloverStats; continuation maps are retained SAME objects, never copies
    /// of mutable Android state. They survive both normal reload and an intervening failure.
    fn rollover_stats(&mut self, now: i64, mut reloaded: impl FnMut() -> Result<()>,
        mut updated: impl FnMut() -> Result<()>) -> Result<()> {
        let start = elapsed_realtime();
        native_log_output::info(native_log_output::SYSTEM, "UserUsageStatsService",
            "Rolling over usage stats");
        let previous_configuration = self.current.values[0].active_configuration.clone();
        let mut packages = native_framework::native_array_set::StringSet::new();
        let mut activities = native_framework::native_array_map::ArrayMap::<String,
            native_framework::native_usage_stats_value::ActivityStates>::new();
        let mut services = native_framework::native_array_map::ArrayMap::<String,
            native_framework::native_usage_stats_value::ForegroundServiceStates>::new();
        let end = self.current.rollover_deadline.wrapping_sub(1);
        for interval in 0..self.current.values.len() {
            let names = self.current.values[interval].package_names(&self.database.mappings);
            for package in names {
                let (activity_map, service_map) = {
                    let usage = self.current.values[interval].usage_for_package(&package, &self.database.mappings);
                    (usage.activity_states(), usage.foreground_service_states())
                };
                let has_activity = !activity_map.lock().unwrap_or_else(PoisonError::into_inner).is_empty();
                let has_service = !service_map.lock().unwrap_or_else(PoisonError::into_inner).is_empty();
                if !has_activity && !has_service { continue; }
                if has_activity {
                    activities.insert(package.clone(), activity_map);
                    self.current.values[interval].update_rollover(&package, None, end, 3, 0, &self.database.mappings);
                }
                if has_service {
                    services.insert(package.clone(), service_map);
                    self.current.values[interval].update_rollover(&package, None, end, 22, 0, &self.database.mappings);
                }
                packages.try_add(package)?;
                if !self.stats_changed { self.stats_changed = true; updated()?; }
            }
            self.current.values[interval].update_configuration_stats_optional(None, end)?;
            self.current.values[interval].commit_time(end);
        }
        self.persist_active_stats()?;
        self.database.prune(now)?;
        // Unlike init's conditional reload, rollover always runs loadActiveStats.
        for (interval, &length) in LENGTHS.iter().enumerate() {
            let latest = self.database.latest_packages(interval)?;
            self.current.values[interval] = match latest {
                Some(stats) if now < stats.begin_time.wrapping_add(length) => stats,
                _ => IntervalPackages::empty(now),
            };
        }
        self.stats_changed = false;
        self.current.rollover_deadline = self.current.values[0].begin_time.wrapping_add(DAY);
        reloaded()?;
        for package in packages.iter() {
            let begin = self.current.values[0].begin_time;
            for interval in &mut self.current.values {
                if let Some(map) = activities.get(package) {
                    // The original mLock excludes mutation here; no callback/borrow crosses
                    // the same-map enumeration or the target UsageStats primitive update.
                    for (&instance, &kind) in map.lock().unwrap_or_else(PoisonError::into_inner).iter() {
                        interval.update_rollover(package, None, begin, kind, instance, &self.database.mappings);
                    }
                }
                if let Some(map) = services.get(package) {
                    for (class, kind) in map.lock().unwrap_or_else(PoisonError::into_inner).iter() {
                        interval.update_rollover(package, Some(class), begin, *kind, 0, &self.database.mappings);
                    }
                }
                interval.update_configuration_stats_optional(previous_configuration.as_ref(), begin)?;
                if !self.stats_changed { self.stats_changed = true; updated()?; }
            }
        }
        self.persist_active_stats()?;
        native_log_output::info(native_log_output::SYSTEM, "UserUsageStatsService",
            &format!("Rolling over usage stats complete. Took {} milliseconds",
                elapsed_realtime().wrapping_sub(start)));
        Ok(())
    }

    /// `checkAndGetTimeLocked` precedes validRange and the database query. A time jump first
    /// persists dirty intervals, shifts disk names, reloads current intervals and invokes the
    /// original UsageStats listener while the enclosing mLock remains held. Dirty-stat
    /// obfuscation and AtomicFile commit stay in this same database owner.
    fn check_and_get_time(&mut self, on_stats_reloaded: impl FnOnce() -> Result<()>)
        -> Result<i64> {
        let now = current_time_millis();
        if !super::time_correction_enabled() { return Ok(now); }
        let realtime = elapsed_realtime();
        let expected = realtime.wrapping_sub(self.real_time_snapshot)
            .wrapping_add(self.system_time_snapshot);
        let difference = now.wrapping_sub(expected);
        // Java Math.abs(Long.MIN_VALUE) remains negative; preserve that overflow case.
        if difference.wrapping_abs() > TIME_CHANGE_THRESHOLD_MILLIS {
            native_log_output::info(native_log_output::SYSTEM, "UserUsageStatsService",
                &format!("Time changed in by {} seconds", difference / 1000));
            self.cached_early_events.clear();
            self.persist_active_stats()?;
            self.database.on_time_changed(now.wrapping_sub(expected))?;
            self.current = load_current_intervals(&self.database, now)?;
            self.stats_changed = false;
            on_stats_reloaded()?;
            self.real_time_snapshot = realtime;
            self.system_time_snapshot = now;
        }
        Ok(now)
    }

    pub(in crate::native_usage_stats_service) fn query_usage_values(&mut self, bucket_type: i32, begin: i64, end: i64,
        on_stats_reloaded: impl FnOnce() -> Result<()>) -> Result<Option<Vec<UsageStatsValue>>> {
        let now = self.check_and_get_time(on_stats_reloaded)?;
        if begin > now || begin >= end { return Ok(None); }
        query_usage_values(&self.database, &self.current, bucket_type, begin, end)
    }
}

/// `UserUsageStatsService.init`'s first latest-file pass and, if any is null,
/// `loadActiveStats`' second pass. A corrupt latest file returns null; it does
/// not select the next-oldest file. The caller still owns the later boot events,
/// update callback, and publication only after full initialization succeeds.
pub(in crate::native_usage_stats_service) fn load_current_intervals(database: &CeDatabase, now: i64)
    -> Result<CurrentIntervals> {
    let mut latest: [Option<IntervalPackages>; 4] = std::array::from_fn(|_| None);
    let mut null_count = 0;
    for (interval, slot) in latest.iter_mut().enumerate() {
        *slot = database.latest_packages(interval)?;
        if slot.is_none() { null_count += 1; }
    }
    if null_count != 0 {
        for (interval, slot) in latest.iter_mut().enumerate() {
            let next = database.latest_packages(interval)?;
            *slot = match next {
                Some(stats) if now < stats.begin_time.wrapping_add(LENGTHS[interval]) =>
                    Some(stats),
                _ => Some(IntervalPackages::empty(now)),
            };
        }
    }
    let values = latest.map(|slot| slot.expect("all current intervals selected"));
    let rollover_deadline = values[0].begin_time.wrapping_add(DAY);
    Ok(CurrentIntervals { values, rollover_deadline, reloaded: null_count != 0 })
}

/// `queryStats` after the original `checkAndGetTimeLocked`/validRange gate.
/// Null means no interval overlaps; Some(empty) means an overlapping interval
/// exists but contains no package values. Disk values are returned directly;
/// only the current mutable interval takes UsageStats' copy constructor.
pub(in crate::native_usage_stats_service) fn query_usage_values(database: &CeDatabase, current: &CurrentIntervals,
    bucket_type: i32, begin: i64, end: i64)
    -> Result<Option<Vec<UsageStatsValue>>> {
    let interval = if bucket_type == INTERVAL_BEST {
        database.best_fit_bucket(begin).unwrap_or(0)
    } else {
        let Ok(interval) = usize::try_from(bucket_type) else { return Ok(None); };
        if interval >= current.values.len() { return Ok(None); }
        interval
    };
    let active = &current.values[interval];
    if begin >= active.end_time { return Ok(None); }
    let truncated_end = active.begin_time.min(end);
    let disk = database.query_disk_packages(interval, begin, truncated_end)?;
    let mut results = match disk {
        None => None,
        Some(intervals) => {
            let mut values = Vec::new();
            for stats in intervals {
                values.extend(stats.deobfuscated_usage_values(&database.mappings)?.0);
            }
            Some(values)
        }
    };
    if begin < active.end_time && end > active.begin_time {
        let values = results.get_or_insert_with(Vec::new);
        let (current_values, _) = active.deobfuscated_usage_values(&database.mappings)?;
        values.extend(current_values.iter().map(UsageStatsValue::copy_constructor));
    }
    Ok(results)
}

#[cfg(native_services_image)]
use native_framework::{native_configuration};
