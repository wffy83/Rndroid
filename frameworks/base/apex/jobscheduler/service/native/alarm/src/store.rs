// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical Native translation of API-34 `LazyAlarmStore`.

use crate::native_alarm::model::{Alarm, FLAG_STANDALONE};
use native_framework::native_arrays::stable_sort_by;

const ALARM_DEADLINE_SLOP_MILLIS: i64 = 500;

#[derive(Default)]
pub(crate) struct LazyAlarmStore {
    // Decreasing delivery-time order, so due alarms are removed from the tail.
    alarms: Vec<Alarm>,
    revision: u64,
}

impl LazyAlarmStore {
    pub(crate) fn is_empty(&self) -> bool {
        self.alarms.is_empty()
    }

    pub(crate) fn add(&mut self, alarm: Alarm) {
        self.revision = self.revision.wrapping_add(1);
        // Original ArrayList Collections.indexedBinarySearch, including which equal element
        // is selected. Equal-deadline order is observable by the subsequent delivery calculator.
        let (mut low, mut high) = (0_isize, self.alarms.len() as isize - 1);
        let index = loop {
            if low > high { break low as usize; }
            let mid = ((low + high) / 2) as usize;
            match alarm.when_elapsed.cmp(&self.alarms[mid].when_elapsed) {
                std::cmp::Ordering::Less => low = mid as isize + 1,
                std::cmp::Ordering::Greater => high = mid as isize - 1,
                std::cmp::Ordering::Equal => break mid,
            }
        };
        self.alarms.insert(index, alarm);
    }

    pub(crate) fn add_all(&mut self, alarms: impl IntoIterator<Item = Alarm>) {
        self.revision = self.revision.wrapping_add(1);
        self.alarms.extend(alarms);
        self.sort_by_deadline();
    }

    pub(crate) fn remove_where(&mut self, mut predicate: impl FnMut(&Alarm) -> bool) -> Vec<Alarm> {
        let mut removed = Vec::new();
        for index in (0..self.alarms.len()).rev() {
            if predicate(&self.alarms[index]) {
                self.revision = self.revision.wrapping_add(1);
                removed.push(self.alarms.remove(index));
            }
        }
        removed
    }

    pub(crate) fn next_wakeup_delivery_time(&self) -> i64 {
        let mut next_wakeup = 0;
        for alarm in self.alarms.iter().rev() {
            if !alarm.wakeup {
                continue;
            }
            if next_wakeup == 0 {
                next_wakeup = alarm.max_when_elapsed;
            } else if alarm.when_elapsed > next_wakeup {
                break;
            } else {
                next_wakeup = next_wakeup.min(alarm.max_when_elapsed);
            }
        }
        next_wakeup
    }

    pub(crate) fn next_delivery_time(&self) -> i64 {
        let Some(first) = self.alarms.last() else {
            return 0;
        };
        let mut next = first.max_when_elapsed;
        for alarm in self.alarms.iter().rev().skip(1) {
            if alarm.when_elapsed > next {
                break;
            }
            next = next.min(alarm.max_when_elapsed);
        }
        next
    }

    pub(crate) fn remove_pending(&mut self, now_elapsed: i64) -> Vec<Alarm> {
        let mut pending = Vec::new();
        let mut send_wakeups = false;
        let mut standalones_only = false;

        while self
            .alarms
            .last()
            .map_or(false, |alarm| alarm.when_elapsed <= now_elapsed)
        {
            let alarm = self.alarms.pop().expect("last alarm disappeared");
            self.revision = self.revision.wrapping_add(1);
            if alarm.wakeup
                && alarm.max_when_elapsed <= now_elapsed.saturating_add(ALARM_DEADLINE_SLOP_MILLIS)
            {
                send_wakeups = true;
            }
            if alarm.flags & FLAG_STANDALONE != 0 {
                standalones_only = true;
            }
            pending.push(alarm);
        }

        let mut deliver = Vec::new();
        for index in (0..pending.len()).rev() {
            let alarm = &pending[index];
            if (!send_wakeups && alarm.wakeup)
                || (standalones_only && alarm.flags & FLAG_STANDALONE == 0)
            {
                continue;
            }
            deliver.push(pending.remove(index));
        }
        self.add_all(pending);
        deliver
    }

    pub(crate) fn update_deliveries(&mut self, mut update: impl FnMut(&mut Alarm) -> bool) -> bool {
        let mut changed = false;
        for alarm in &mut self.alarms {
            changed |= update(alarm);
        }
        if changed {
            self.revision = self.revision.wrapping_add(1);
            self.sort_by_deadline();
        }
        changed
    }

    // Split the original foreach calculation from the short Rust borrow. UsageStats calls may
    // reenter Alarm under its Android monitor. Keep ArrayList iteration order and fail-fast
    // structural-change behavior, while committing each completed calculation immediately.
    pub(crate) fn delivery_revision(&self) -> u64 { self.revision }
    pub(crate) fn delivery_at(&self, index: usize, revision: u64)
        -> Result<Option<Alarm>, crate::native_alarm::AlarmError> {
        if index == self.alarms.len() { return Ok(None); }
        if revision != self.revision {
            return Err(crate::native_alarm::AlarmError::IllegalState("ConcurrentModificationException: LazyAlarmStore".into()));
        }
        self.alarms.get(index).cloned().map(Some).ok_or_else(||
            crate::native_alarm::AlarmError::IllegalState("NoSuchElementException: LazyAlarmStore".into()))
    }
    pub(crate) fn delivery_by_id_mut(&mut self, id: u64) -> Option<&mut Alarm> {
        self.alarms.iter_mut().find(|alarm| alarm.id == id)
    }
    pub(crate) fn finish_delivery_updates(&mut self, changed: bool) {
        if changed {
            self.revision = self.revision.wrapping_add(1);
            self.sort_by_deadline();
        }
    }

    fn sort_by_deadline(&mut self) {
        stable_sort_by(&mut self.alarms, |left, right| {
            right.when_elapsed.cmp(&left.when_elapsed)
        });
    }

    /// Ascending delivery-time snapshot, matching `AlarmStore.asList()`.
    pub(crate) fn as_list(&self) -> Vec<Alarm> {
        self.alarms.iter().rev().cloned().collect()
    }
}
