// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS.mPidsSelfLocked: the original PID monitor and references, not a second process registry.
use super::{lock_unpoisoned, ProcessKey, ProcessRecord, ProcessRecordReference};
use binder::SpIBinder;
use parking_lot::ReentrantMutex;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

#[derive(Default)]
struct PidMonitor {
    owner: ReentrantMutex<()>,
    records: Mutex<BTreeMap<i32, PidEntry>>,
}

struct PidEntry {
    reference: Arc<ProcessRecordReference>,
    // mPidsSelfLocked retains the original app even after mProcessNames.remove. Most
    // callers carry its full value on their stack; an exceptional return transfers that
    // lease here until the original PID entry is removed/replaced. No name is restored.
    removed_record: Option<Box<ProcessRecord>>,
}

#[derive(Clone, Default)]
pub(super) struct ProcessPidMap { inner: Arc<PidMonitor> }

impl ProcessPidMap {
    /// Original get(pid) interval; subsequent RenderThread work is outside this PID monitor.
    pub(super) fn record_for_render_thread(&self, pid: i32) -> Option<Arc<ProcessRecordReference>> {
        let _owner = self.inner.owner.lock();
        lock_unpoisoned(&self.inner.records).get(&pid)
            .map(|entry| Arc::clone(&entry.reference))
    }
    /// Borrow the actual private row retained by this exact PID entry after a name
    /// removal failed. A replacement app is never selected and no name is reinserted.
    pub(super) fn removed_record_lease(&self, pid: i32,
        app: &Arc<ProcessRecordReference>) -> RemovedRecordLease {
        let mut lease = RemovedRecordLease { map: self.clone(), pid,
            app: Arc::clone(app), record: None };
        lease.refresh();
        lease
    }
    /// AMS.killPids samples both passes under mPidsSelfLocked, without AMS or
    /// mProcLock. The Handler subsequently retains these exact ProcessRecords;
    /// a name/PID lookup there could select a replacement generation.
    pub(super) fn kill_candidates(&self, pids: &[i32], secure: bool, reason: &str)
        -> Vec<Arc<ProcessRecordReference>> {
        let _owner = self.inner.owner.lock();
        let mut worst = 0;
        for pid in pids {
            let record = lock_unpoisoned(&self.inner.records).get(pid)
                .map(|entry| Arc::clone(&entry.reference));
            if let Some(record) = record {
                let adjustment = lock_unpoisoned(&record.process_state).set_adj;
                if adjustment > worst { worst = adjustment; }
            }
        }
        if worst < super::CACHED_APP_MAX_ADJ && worst > super::CACHED_APP_MIN_ADJ {
            worst = super::CACHED_APP_MIN_ADJ;
        }
        if !secure && worst < super::SERVICE_ADJ { worst = super::SERVICE_ADJ; }
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "ActivityManager", &format!("Killing processes {reason} at adjustment {worst}"));
        let mut candidates = Vec::new();
        for pid in pids {
            let record = lock_unpoisoned(&self.inner.records).get(pid)
                .map(|entry| Arc::clone(&entry.reference));
            let Some(record) = record else { continue; };
            let adjustment = lock_unpoisoned(&record.process_state).set_adj;
            if adjustment >= worst && !record.is_killed_by_am() { candidates.push(record); }
        }
        candidates
    }
    /// Actual mPidsSelfLocked.get(pid) and its enclosing monitor interval. The field
    /// borrow ends before the callback, which may log or retain the original WPC.
    /// In particular, a removed name-map row remains this same PID-table record.
    pub(super) fn with_locked_record<T>(&self, pid: i32,
        read: impl FnOnce(Option<Arc<ProcessRecordReference>>) -> T) -> T {
        let _owner = self.inner.owner.lock();
        let reference = lock_unpoisoned(&self.inner.records).get(&pid)
            .map(|entry| Arc::clone(&entry.reference));
        read(reference)
    }

    /// AMS MainHandler's NOTIFY_CLEARTEXT_NETWORK_MSG enters mProcLock before calling this.
    /// Hold the original PID monitor during the ascending SparseArray-style traversal and
    /// each outgoing ApplicationThread call; a copied PID snapshot would change its lifetime.
    pub(super) fn for_each_cleartext_thread(&self, uid: i32,
        mut notify: impl FnMut(&SpIBinder) -> binder::Result<()>) -> binder::Result<()> {
        let _owner = self.inner.owner.lock();
        let mut index = 0;
        loop {
            // Java SparseArray.size/valueAt are re-read at each index while its monitor is
            // reentrant. Drop the Rust storage borrow before calling an in-process app thread,
            // so a same-thread reentry can use this very PID map without deadlocking.
            let reference = lock_unpoisoned(&self.inner.records).values().nth(index)
                .map(|entry| Arc::clone(&entry.reference));
            let Some(reference) = reference else { break; };
            if i32::try_from(reference.key.uid).ok() == Some(uid) {
                if let Some(thread) = reference.get() { notify(&thread)?; }
            }
            index += 1;
        }
        Ok(())
    }

    /// Input-dispatch latency ends immediately after the original PID monitor is
    /// acquired, BEFORE the map read. No state borrow spans either caller callback.
    pub(super) fn with_input_anr_record<T>(&self,pid:i32,acquired:impl FnOnce(),
        read:impl FnOnce(Option<Arc<ProcessRecordReference>>)->T)->T {
        let _owner=self.inner.owner.lock();
        acquired();
        let reference=lock_unpoisoned(&self.inner.records).get(&pid)
            .map(|entry|Arc::clone(&entry.reference));
        read(reference)
    }

    // AppProfiler holds ProcessCpuTracker's monitor, then BatteryStatsImpl's monitor, then
    // mPidsSelfLocked. This method never acquires the AMS state lock or mProcLock.
    pub(super) fn account_cpu_sample(&self, pid: i32, user_ms: i32, system_ms: i32)
        -> Option<(u32, String)> {
        let _owner = self.inner.owner.lock();
        let record = lock_unpoisoned(&self.inner.records).get(&pid)
            .map(|entry| Arc::clone(&entry.reference))?;
        let mut fields = lock_unpoisoned(&record.fields);
        let next = fields.cur_cpu_time.wrapping_add(i64::from(user_ms.wrapping_add(system_ms)));
        fields.cur_cpu_time = next;
        if fields.last_cpu_time == 0 { fields.last_cpu_time = next; }
        Some((record.application_uid, record.key.process_name.clone()))
    }
    pub(super) fn key(&self, pid: &i32) -> Option<ProcessKey> {
        let _owner = self.inner.owner.lock();
        lock_unpoisoned(&self.inner.records).get(pid).map(|entry| entry.reference.key.clone())
    }
    pub(super) fn contains_key(&self, pid: &i32) -> bool {
        let _owner = self.inner.owner.lock();
        lock_unpoisoned(&self.inner.records).contains_key(pid)
    }
    pub(super) fn is_empty(&self) -> bool {
        let _owner = self.inner.owner.lock();
        lock_unpoisoned(&self.inner.records).is_empty()
    }
    pub(super) fn insert(&self, pid: i32, record: Arc<ProcessRecordReference>) -> Option<ProcessKey> {
        let previous = {
            let _owner = self.inner.owner.lock();
            lock_unpoisoned(&self.inner.records).insert(pid,
                PidEntry { reference: record, removed_record: None })
        };
        previous.map(|entry| entry.reference.key.clone())
    }
    pub(super) fn remove(&self, pid: &i32) -> Option<ProcessKey> {
        let previous = {
            let _owner = self.inner.owner.lock();
            lock_unpoisoned(&self.inner.records).remove(pid)
        };
        previous.map(|entry| entry.reference.key.clone())
    }

    pub(super) fn retain_removed_record(&self, record: ProcessRecord) {
        let _owner = self.inner.owner.lock();
        let mut entries = lock_unpoisoned(&self.inner.records);
        if let Some(entry) = entries.get_mut(&record.pid()) {
            if Arc::ptr_eq(&entry.reference, &record.thread) {
                entry.removed_record = Some(Box::new(record));
            }
        }
    }

    // No AMS or mProcLock acquisition: API-34 reads proc.info.flags under the PID monitor.
    // Keep the same ProcessRecord identity through the subsequent independent AMS interval.
    pub(super) fn boot_update_processes(&self) -> Vec<Arc<ProcessRecordReference>> {
        let _owner = self.inner.owner.lock();
        lock_unpoisoned(&self.inner.records).values().rev().map(|entry| &entry.reference)
            .filter(|record| record.application_info_flags().public & 8 == 0)
            .cloned().collect()
    }
}

pub(super) struct RemovedRecordLease {
    map: ProcessPidMap,
    pid: i32,
    app: Arc<ProcessRecordReference>,
    pub(super) record: Option<Box<ProcessRecord>>,
}

impl RemovedRecordLease {
    pub(super) fn refresh(&mut self) {
        if self.record.is_some() { return; }
        let _owner = self.map.inner.owner.lock();
        let mut entries = lock_unpoisoned(&self.map.inner.records);
        if let Some(entry) = entries.get_mut(&self.pid) {
            if Arc::ptr_eq(&entry.reference, &self.app) {
                self.record = entry.removed_record.take();
            }
        }
    }
}

impl Drop for RemovedRecordLease {
    fn drop(&mut self) {
        // An escaping failure leaves the original PID entry and its row intact.
        // Do not restore a name, select a replacement, or release under a field borrow.
        if let Some(record) = self.record.take() { self.map.retain_removed_record(*record); }
    }
}
