// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/PendingJobQueue.java
// Copyright (C) 2022 The Android Open Source Project

//! The original per-source-UID PendingJobQueue, owned by JobSchedulerService.mLock.
//! A queued JobStatus retains the same runtime allocation as JobStore and controllers.

use crate::native_job_store::StoredJob;
use std::{cmp::Ordering, collections::BTreeMap, sync::Arc};

struct AdjustedJob {
    job: StoredJob,
    adjusted_enqueue: i64,
}

#[derive(Default)]
struct AppQueue {
    jobs: Vec<AdjustedJob>,
    cursor: usize,
}

fn same_job(left: &StoredJob, right: &StoredJob) -> bool {
    Arc::ptr_eq(&left.runtime, &right.runtime)
}

fn priority(job: &StoredJob) -> i32 {
    job.effective_priority().expect("JobStatus runtime before PendingJobQueue comparison")
}

fn order(left: &StoredJob, right: &StoredJob) -> Ordering {
    if same_job(left, right) { return Ordering::Equal; }
    let (left_override, left_bias, left_time) = left.runtime.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or((0, 0, 0),
            |state| (state.override_state, state.last_evaluated_bias, state.enqueue_time));
    let (right_override, right_bias, right_time) = right.runtime.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or((0, 0, 0),
            |state| (state.override_state, state.last_evaluated_bias, state.enqueue_time));
    let left_fields = left.info.fields();
    let right_fields = right.info.fields();
    right_override.cmp(&left_override)
        .then_with(|| (right_fields.flags & (1 << 5) != 0)
            .cmp(&(left_fields.flags & (1 << 5) != 0)))
        .then_with(|| (right_fields.flags & (1 << 4) != 0)
            .cmp(&(left_fields.flags & (1 << 4) != 0)))
        .then_with(|| if left.key.namespace == right.key.namespace {
            priority(right).cmp(&priority(left))
        } else { Ordering::Equal })
        .then_with(|| right_bias.cmp(&left_bias))
        .then_with(|| left_time.cmp(&right_time))
}

impl AppQueue {
    fn add(&mut self, job: StoredJob) {
        let enqueue = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(0, |state| state.enqueue_time);
        let mut low = 0;
        let mut high = self.jobs.len();
        while low < high {
            let middle = (low + high) / 2;
            match order(&self.jobs[middle].job, &job) {
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
                Ordering::Equal => { low = middle; break; },
            }
        }
        let position = low;
        self.jobs.insert(position, AdjustedJob { job, adjusted_enqueue: enqueue });
        if position < self.cursor { self.cursor = position; }
        if position > 0 {
            self.jobs[position].adjusted_enqueue = self.jobs[position].adjusted_enqueue
                .max(self.jobs[position - 1].adjusted_enqueue);
        }
        let adjusted = self.jobs[position].adjusted_enqueue;
        for following in self.jobs.iter_mut().skip(position + 1) {
            if adjusted < following.adjusted_enqueue { break; }
            following.adjusted_enqueue = adjusted;
        }
    }

    fn add_all(&mut self, jobs: Vec<StoredJob>) {
        // AppJobQueue.addAll visits its supplied list backwards, then normalizes adjusted
        // timestamps from the earliest inserted index. add() performs the same normalization
        // incrementally while preserving the same object identity and comparator.
        for job in jobs.into_iter().rev() { self.add(job); }
    }

    fn next(&mut self) -> Option<StoredJob> {
        let job = self.jobs.get(self.cursor)?.job.clone();
        self.cursor += 1;
        Some(job)
    }

    fn peek(&self) -> Option<(i64, i32)> {
        let entry = self.jobs.get(self.cursor)?;
        let override_state = entry.job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map_or(0, |state| state.override_state);
        Some((entry.adjusted_enqueue, override_state))
    }

    fn remove(&mut self, job: &StoredJob) -> bool {
        let Some(position) = self.jobs.iter().position(|entry| same_job(&entry.job, job))
            else { return false; };
        self.jobs.remove(position);
        if position < self.cursor { self.cursor -= 1; }
        true
    }
}

/// Source-UID queues use original per-app ordering and batch iteration rules.
#[derive(Default)]
pub(crate) struct PendingJobQueue {
    apps: BTreeMap<i32, AppQueue>,
    size: usize,
    front_uid: Option<i32>,
    pull_count: usize,
}

impl PendingJobQueue {
    pub(crate) fn size(&self) -> usize { self.size }

    pub(crate) fn contains(&self, job: &StoredJob) -> bool {
        self.apps.get(&job.source_uid).map_or(false, |app|
            app.jobs.iter().any(|entry| same_job(&entry.job, job)))
    }

    pub(crate) fn add(&mut self, job: StoredJob) {
        self.apps.entry(job.source_uid).or_default().add(job);
        self.size += 1;
        self.front_uid = None;
    }

    pub(crate) fn add_all(&mut self, jobs: &[StoredJob]) {
        let mut by_uid: BTreeMap<i32, Vec<StoredJob>> = BTreeMap::new();
        for job in jobs.iter().rev() {
            by_uid.entry(job.source_uid).or_default().push(job.clone());
        }
        for (uid, group) in by_uid.into_iter().rev() {
            self.apps.entry(uid).or_default().add_all(group);
        }
        self.size += jobs.len();
        self.front_uid = None;
    }

    pub(crate) fn remove(&mut self, job: &StoredJob) -> bool {
        let Some(app) = self.apps.get_mut(&job.source_uid) else { return false; };
        if !app.remove(job) { return false; }
        self.size -= 1;
        if app.jobs.is_empty() { self.apps.remove(&job.source_uid); }
        self.front_uid = None;
        true
    }

    pub(crate) fn clear(&mut self) {
        self.apps.clear();
        self.size = 0;
        self.front_uid = None;
        self.pull_count = 0;
    }

    pub(crate) fn reset_iterator(&mut self) {
        for app in self.apps.values_mut() { app.cursor = 0; }
        self.front_uid = None;
        self.pull_count = 0;
    }

    pub(crate) fn next(&mut self) -> Option<StoredJob> {
        let available = self.apps.values().filter(|app| app.peek().is_some()).count();
        if available == 0 { return None; }
        let uid = self.front_uid.filter(|uid| self.apps.get(uid)
            .and_then(AppQueue::peek).is_some()).unwrap_or_else(|| {
            self.apps.iter().filter_map(|(uid, app)| app.peek().map(|peek| (*uid, peek)))
                .min_by(|left, right| right.1.1.cmp(&left.1.1)
                    .then_with(|| left.1.0.cmp(&right.1.0)))
                .expect("at least one AppJobQueue has a next job").0
        });
        let app = self.apps.get_mut(&uid).expect("selected AppJobQueue remains allocated");
        let job = app.next()?;
        self.pull_count += 1;
        let pull_limit = (((available - 1) >> 2) + 1).min(3);
        let override_state = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map_or(0, |state| state.override_state);
        if self.pull_count >= pull_limit || app.peek().map_or(true, |peek|
            peek.1 != override_state) {
            self.front_uid = None;
            self.pull_count = 0;
        } else { self.front_uid = Some(uid); }
        Some(job)
    }
}
