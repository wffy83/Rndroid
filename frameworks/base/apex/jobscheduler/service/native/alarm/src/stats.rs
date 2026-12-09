// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/alarm/Alarm.java
// Copyright (C) 2020 The Android Open Source Project

//! AlarmManagerService BroadcastStats/FilterStats, protected by the original Alarm mLock.
//! Arc retains the same records after package cleanup while deliveries are still in flight.
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};

/// Original FrameworkStatsLog.WALL_CLOCK_TIME_SHIFTED call at accepted kernel time changes.
pub(crate) fn wall_clock_time_shifted(now_rtc: i64) {
    extern "C" { fn native_alarm_log_wall_clock_time_shifted(now_rtc: i64); }
    unsafe { native_alarm_log_wall_clock_time_shifted(now_rtc); }
}

#[derive(Default)]
struct Totals {
    aggregate_time: i64,
    count: i32,
    num_wakeup: i32,
    start_time: i64,
    nesting: i32,
}
impl Totals {
    fn begin(&mut self, now: i64) {
        self.count = self.count.wrapping_add(1);
        if self.nesting == 0 { self.nesting = 1; self.start_time = now; }
        else { self.nesting = self.nesting.wrapping_add(1); }
    }
    fn finish(&mut self, now: i64) {
        self.nesting = self.nesting.wrapping_sub(1);
        if self.nesting <= 0 {
            self.nesting = 0;
            self.aggregate_time = self.aggregate_time.wrapping_add(now.wrapping_sub(self.start_time));
        }
    }
}

pub(crate) struct BroadcastStats {
    // Original record identity must survive removal from mBroadcastStats. Dump wiring is pending.
    #[allow(dead_code)]
    uid: i32,
    #[allow(dead_code)]
    package: Option<String>,
    totals: Totals,
    filters: BTreeMap<Option<Arc<str>>, Arc<Mutex<FilterStats>>>,
}
#[derive(Default)]
struct FilterStats {
    // Original lastTime is recorded at InFlight construction, before dispatch counters start.
    // Dump/proto readers are not wired yet; retaining it here avoids losing actual history.
    #[allow(dead_code)]
    last_time: i64,
    totals: Totals,
}

pub(crate) type BroadcastStatistics = BTreeMap<(i32, Option<String>), Arc<Mutex<BroadcastStats>>>;

#[derive(Clone)]
pub(crate) struct FlightStats {
    broadcast: Arc<Mutex<BroadcastStats>>,
    filter: Arc<Mutex<FilterStats>>,
}

pub(crate) fn for_delivery(
    stats: &mut BroadcastStatistics, uid: i32, package: Option<String>,
    tag: Option<Arc<str>>, now: i64,
) -> FlightStats {
    let broadcast = stats.entry((uid, package.clone())).or_insert_with(|| Arc::new(Mutex::new(
        BroadcastStats { uid, package, totals: Totals::default(), filters: BTreeMap::new() }
    ))).clone();
    let filter = lock(&broadcast).filters.entry(tag)
        .or_insert_with(|| Arc::new(Mutex::new(FilterStats::default()))).clone();
    lock(&filter).last_time = now;
    FlightStats { broadcast, filter }
}

impl FlightStats {
    pub(crate) fn begin(&self, now: i64, wakeup: bool) {
        lock(&self.broadcast).totals.begin(now);
        lock(&self.filter).totals.begin(now);
        if wakeup {
            let mut broadcast = lock(&self.broadcast);
            broadcast.totals.num_wakeup = broadcast.totals.num_wakeup.wrapping_add(1);
            let mut filter = lock(&self.filter);
            filter.totals.num_wakeup = filter.totals.num_wakeup.wrapping_add(1);
        }
    }
    pub(crate) fn finish(&self, now: i64) {
        lock(&self.broadcast).totals.finish(now);
        lock(&self.filter).totals.finish(now);
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
