// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/JobPackageTracker.java
// Copyright (C) 2016 The Android Open Source Project

//! JobPackageTracker's process-local pending/active time datasets.
//! All callers hold JobSchedulerService.mLock; this short Rust mutex never crosses a callback.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
use crate::native_job_store::StoredJob;
use native_handler_runtime::uptime_millis;
use native_system_clock_client::elapsed_realtime;
use std::{collections::{BTreeMap, VecDeque}, sync::Mutex,
    time::{SystemTime, UNIX_EPOCH}};

const BATCHING_TIME_MS: i64 = 30 * 60 * 1_000;
const NUM_HISTORY: usize = 5;

#[derive(Clone, Default)]
struct PackageEntry {
    pending_nesting: i32,
    pending_count: i32,
    pending_start: i64,
    past_pending: i64,
    active_nesting: i32,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys count; the dump consumer is not admitted.
    active_count: i32,
    active_start: i64,
    past_active: i64,
    active_top_nesting: i32,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys count; the dump consumer is not admitted.
    active_top_count: i32,
    active_top_start: i64,
    past_active_top: i64,
    stop_reasons: BTreeMap<i32, i32>,
}
impl PackageEntry {
    fn pending_time(&self, now: i64) -> i64 {
        self.past_pending + if self.pending_nesting > 0 { now - self.pending_start } else { 0 }
    }
    fn active_time(&self, now: i64) -> i64 {
        self.past_active + if self.active_nesting > 0 { now - self.active_start } else { 0 }
    }
    fn active_top_time(&self, now: i64) -> i64 {
        self.past_active_top + if self.active_top_nesting > 0 {
            now - self.active_top_start
        } else { 0 }
    }
}

struct DataSet {
    start_uptime: i64,
    summed_time: i64,
    entries: BTreeMap<(i32, String), PackageEntry>,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys peak; retained while execution still writes it.
    max_total_active: i32,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys peak; retained while execution still writes it.
    max_fg_active: i32,
}
impl DataSet {
    fn new(start_uptime: i64) -> Self {
        Self { start_uptime, summed_time: 0, entries: BTreeMap::new(),
            max_total_active: 0, max_fg_active: 0 }
    }
    fn total_time(&self, now: i64) -> i64 {
        if self.summed_time > 0 { self.summed_time } else { now - self.start_uptime }
    }
}

struct TrackerState { current: DataSet, last: VecDeque<DataSet>, events: VecDeque<TrackerEvent> }

struct TrackerEvent {
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    command: i32,
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    elapsed: i64,
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    uid: i32,
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    battery_name: String,
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    job_id: i32,
    #[allow(dead_code)] // Original JobScheduler dumpsys history; producer remains live.
    debug_reason: Option<String>,
}

/// The original single tracker instance shared by JobSchedulerService and every context.
pub(crate) struct JobPackageTracker {
    #[allow(dead_code)] // AOSP JobScheduler dumpsys clock header; startup still samples it.
    pub(crate) start_uptime: i64,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys clock header; startup still samples it.
    pub(crate) start_elapsed: i64,
    #[allow(dead_code)] // AOSP JobScheduler dumpsys clock header; startup still samples it.
    pub(crate) start_wall: i64,
    data: Mutex<TrackerState>,
}

fn wall_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH)
        .map(|time| time.as_millis() as i64)
        .unwrap_or_else(|error| -(error.duration().as_millis() as i64))
}

impl JobPackageTracker {
    /// DataSet samples uptime, elapsed and wall time in original field-initializer order.
    pub(crate) fn new() -> Self {
        let uptime = uptime_millis() as i64;
        let elapsed = elapsed_realtime();
        let wall = wall_millis();
        Self { start_uptime: uptime, start_elapsed: elapsed, start_wall: wall,
            data: Mutex::new(TrackerState { current: DataSet::new(uptime),
                last: VecDeque::new(), events: VecDeque::new() }) }
    }

    fn rebatch(state: &mut TrackerState, now: i64) {
        let total = state.current.total_time(now);
        if total <= BATCHING_TIME_MS { return; }
        let mut finished = std::mem::replace(&mut state.current, DataSet::new(now));
        finished.summed_time = total;
        for (key, entry) in &mut finished.entries {
            let next = state.current.entries.entry(key.clone()).or_default();
            if entry.pending_nesting > 0 {
                entry.past_pending += now - entry.pending_start;
                next.pending_nesting = entry.pending_nesting;
                next.pending_start = now;
                entry.pending_nesting = 0;
            }
            if entry.active_nesting > 0 {
                entry.past_active += now - entry.active_start;
                next.active_nesting = entry.active_nesting;
                next.active_start = now;
                entry.active_nesting = 0;
            }
            if entry.active_top_nesting > 0 {
                entry.past_active_top += now - entry.active_top_start;
                next.active_top_nesting = entry.active_top_nesting;
                next.active_top_start = now;
                entry.active_top_nesting = 0;
            }
        }
        state.last.push_front(finished);
        state.last.truncate(NUM_HISTORY);
    }

    pub(crate) fn note_pending(&self, job: &StoredJob) {
        let now = uptime_millis() as i64;
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("JobStatus runtime before notePending").made_pending = now;
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::rebatch(&mut data, now);
        let package = job.source_package.as_ref().expect("JobStatus source package");
        let entry = data.current.entries.entry((job.source_uid, package.clone()))
            .or_default();
        if entry.pending_nesting == 0 {
            entry.pending_start = now;
            entry.pending_count += 1;
        }
        entry.pending_nesting += 1;
    }

    pub(crate) fn note_nonpending(&self, job: &StoredJob) {
        let now = uptime_millis() as i64;
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let package = job.source_package.as_ref().expect("JobStatus source package");
        let entry = data.current.entries.entry((job.source_uid, package.clone()))
            .or_default();
        if entry.pending_nesting == 1 { entry.past_pending += now - entry.pending_start; }
        entry.pending_nesting -= 1;
        Self::rebatch(&mut data, now);
    }

    pub(crate) fn note_active(&self, job: &StoredJob, battery_name: String) {
        let now = uptime_millis() as i64;
        let top = {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().expect("JobStatus runtime before noteActive");
            runtime.made_active = now;
            runtime.last_evaluated_bias >= 40
        };
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::rebatch(&mut data, now);
        let package = job.source_package.as_ref().expect("JobStatus source package");
        let entry = data.current.entries.entry((job.source_uid, package.clone()))
            .or_default();
        if top {
            if entry.active_top_nesting == 0 {
                entry.active_top_start = now;
                entry.active_top_count += 1;
            }
            entry.active_top_nesting += 1;
        } else {
            if entry.active_nesting == 0 {
                entry.active_start = now;
                entry.active_count += 1;
            }
            entry.active_nesting += 1;
        }
        data.events.push_back(TrackerEvent { command: if job.info.fields().periodic { 3 } else { 1 },
            elapsed: elapsed_realtime(), uid: job.source_uid, battery_name,
            job_id: job.key.job_id, debug_reason: None });
        if data.events.len() > 100 { data.events.pop_front(); }
    }

    pub(crate) fn note_inactive(&self, job: &StoredJob, stop_reason: i32,
        battery_name: String, debug_reason: Option<String>) {
        let now = uptime_millis() as i64;
        let top = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("JobStatus runtime before noteInactive").last_evaluated_bias >= 40;
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let package = job.source_package.as_ref().expect("JobStatus source package");
        let entry = data.current.entries.entry((job.source_uid, package.clone()))
            .or_default();
        if top {
            if entry.active_top_nesting == 1 {
                entry.past_active_top += now - entry.active_top_start;
            }
            entry.active_top_nesting -= 1;
        } else {
            if entry.active_nesting == 1 { entry.past_active += now - entry.active_start; }
            entry.active_nesting -= 1;
        }
        *entry.stop_reasons.entry(stop_reason).or_default() += 1;
        Self::rebatch(&mut data, now);
        data.events.push_back(TrackerEvent { command: (if job.info.fields().periodic { 4 } else { 2 })
            | ((stop_reason << 8) & 0xff00), elapsed: elapsed_realtime(),
            uid: job.source_uid, battery_name, job_id: job.key.job_id, debug_reason });
        if data.events.len() > 100 { data.events.pop_front(); }
    }

    pub(crate) fn note_concurrency(&self, total: i32, foreground: i32) {
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        data.current.max_total_active = data.current.max_total_active.max(total);
        data.current.max_fg_active = data.current.max_fg_active.max(foreground);
    }

    pub(crate) fn load_factor(&self, job: &StoredJob) -> f32 {
        let now = uptime_millis() as i64;
        let data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let package = job.source_package.as_ref().expect("JobStatus source package");
        let key = (job.source_uid, package.clone());
        let current = data.current.entries.get(&key);
        let last = data.last.front().and_then(|set| set.entries.get(&key));
        if current.is_none() && last.is_none() { return 0.0; }
        let mut time = current.map_or(0, |entry| entry.pending_time(now) + entry.active_time(now)
            + entry.active_top_time(now));
        let mut period = data.current.total_time(now);
        if let (Some(previous), Some(entry)) = (data.last.front(), last) {
            time += entry.pending_time(now) + entry.active_time(now) + entry.active_top_time(now);
            period += previous.total_time(now);
        }
        time as f32 / period as f32
    }
}
