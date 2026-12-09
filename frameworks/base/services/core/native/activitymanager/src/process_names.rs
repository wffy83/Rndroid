// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessList's single mProcessNames index, readable under AMS or mProcLock, written under both.
//! Private slots hold AMS-borrowed record data; they are not a second name/PID registry.

use super::{lock_unpoisoned, ProcessKey, ProcessRecord, ProcessRecordReference};
use binder::SpIBinder;
use parking_lot::ReentrantMutex;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

struct Entry {
    slot: usize,
    record: Arc<ProcessRecordReference>,
}

// ProcessMap's ArrayMap<String, SparseArray<ProcessRecord>> iteration: signed String hash,
// insertion order within a hash collision, then signed UID order. No Java/VM owner is added.
pub(super) struct NameGroup {
    hash: i32,
    name: String,
    uids: Mutex<BTreeMap<i32, Entry>>,
}

impl NameGroup {
    pub(super) fn size(&self) -> usize { lock_unpoisoned(&self.uids).len() }
    pub(super) fn record_at(&self, index: usize) -> Option<Arc<ProcessRecordReference>> {
        lock_unpoisoned(&self.uids).values().nth(index)
            .map(|entry| Arc::clone(&entry.record))
    }
}

pub(super) struct ProcessNames {
    pub(super) process_lock: Arc<ReentrantMutex<()>>,
    groups: Mutex<Vec<Arc<NameGroup>>>,
}

impl ProcessNames {
    // killPackageProcessesLSP captures the outer count, then each live
    // SparseArray and its count. The same group allocation must remain the
    // selected inner array across a reentrant Package query.
    pub(super) fn group_count(&self) -> usize {
        lock_unpoisoned(&self.groups).len()
    }
    pub(super) fn group_at(&self, index: usize) -> Option<Arc<NameGroup>> {
        lock_unpoisoned(&self.groups).get(index).map(Arc::clone)
    }

    // Caller owns AMS or mProcLock. Only ProcessRecordMap's &mut operations can change membership.
    fn slot(&self, key: &ProcessKey) -> Option<usize> {
        lock_unpoisoned(&self.groups).iter().find(|group| group.name == key.process_name)
            .and_then(|group| lock_unpoisoned(&group.uids).get(&(key.uid as i32))
                .map(|entry| entry.slot))
    }

    pub(super) fn find_application_thread(&self, app: &SpIBinder)
        -> Option<Arc<ProcessRecordReference>> {
        // Match original findAppProcessLOSP; no attachment/readiness/UID gate or LRU lookup.
        lock_unpoisoned(&self.groups).iter().find_map(|group| {
            lock_unpoisoned(&group.uids).values()
                .find(|entry| entry.record.get().as_ref() == Some(app))
                .map(|entry| Arc::clone(&entry.record))
        })
    }
}

pub(super) struct ProcessRecordMap {
    pub(super) names: Arc<ProcessNames>,
    // Boxing releases each removed record's allocation even if an earlier slot remains a hole.
    slots: Vec<Option<Box<ProcessRecord>>>,
    free_slots: Vec<usize>,
}

impl ProcessRecordMap {
    pub(super) fn new(process_lock: Arc<ReentrantMutex<()>>) -> Self {
        Self { names: Arc::new(ProcessNames { process_lock, groups: Mutex::new(Vec::new()) }),
            slots: Vec::new(), free_slots: Vec::new() }
    }

    pub(super) fn get(&self, key: &ProcessKey) -> Option<&ProcessRecord> {
        self.slots[self.names.slot(key)?].as_deref()
    }

    pub(super) fn get_mut(&mut self, key: &ProcessKey) -> Option<&mut ProcessRecord> {
        let slot = self.names.slot(key)?;
        self.slots[slot].as_deref_mut()
    }

    pub(super) fn contains_key(&self, key: &ProcessKey) -> bool { self.names.slot(key).is_some() }

    pub(super) fn is_empty(&self) -> bool { lock_unpoisoned(&self.names.groups).is_empty() }

    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = (&ProcessKey, &ProcessRecord)> {
        let slots: Vec<_> = lock_unpoisoned(&self.names.groups).iter()
            .flat_map(|group| lock_unpoisoned(&group.uids).values()
                .map(|entry| entry.slot).collect::<Vec<_>>()).collect();
        // The AMS borrow prevents insert/remove while this iterator exists. The mProcLock-only
        // reader never borrows the private slots or tries to acquire AMS.
        slots.into_iter().map(move |slot| {
            let record = self.slots[slot].as_deref().expect("ProcessMap points to an empty slot");
            (&record.spec.key, record)
        })
    }

    pub(super) fn values(&self) -> impl DoubleEndedIterator<Item = &ProcessRecord> {
        self.iter().map(|(_, record)| record)
    }

    pub(super) fn insert(&mut self, key: ProcessKey, record: ProcessRecord) -> Option<ProcessRecord> {
        debug_assert_eq!(key, record.spec.key);
        debug_assert!(Arc::ptr_eq(&self.names.process_lock, &record.thread.process_lock));
        let _process = self.names.process_lock.lock();
        let mut groups = lock_unpoisoned(&self.names.groups);
        let existing = groups.iter().position(|group| group.name == key.process_name);
        if let Some(index) = existing {
            let mut uids = lock_unpoisoned(&groups[index].uids);
            if let Some(entry) = uids.get_mut(&(key.uid as i32)) {
                let previous = std::mem::replace(self.slots[entry.slot].as_deref_mut()
                    .expect("ProcessMap points to an empty slot"), record);
                entry.record = Arc::clone(&self.slots[entry.slot].as_deref().unwrap().thread);
                return Some(previous);
            }
        }
        let reference = Arc::clone(&record.thread);
        let slot = match self.free_slots.pop() {
            Some(slot) => { self.slots[slot] = Some(Box::new(record)); slot }
            None => { self.slots.push(Some(Box::new(record))); self.slots.len() - 1 }
        };
        let index = existing.unwrap_or_else(|| {
            let hash = key.process_name.encode_utf16().fold(0i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
            // ArrayMap.indexOf's insertion point is the END of the equal-hash run.
            let index = groups.iter().position(|group| group.hash > hash).unwrap_or(groups.len());
            groups.insert(index, Arc::new(NameGroup { hash, name: key.process_name.clone(),
                uids: Mutex::new(BTreeMap::new()) }));
            index
        });
        lock_unpoisoned(&groups[index].uids).insert(key.uid as i32, Entry { slot, record: reference });
        None
    }

    pub(super) fn remove(&mut self, key: &ProcessKey) -> Option<ProcessRecord> {
        let _process = self.names.process_lock.lock();
        let mut groups = lock_unpoisoned(&self.names.groups);
        let index = groups.iter().position(|group| group.name == key.process_name)?;
        let entry = lock_unpoisoned(&groups[index].uids).remove(&(key.uid as i32))?;
        if lock_unpoisoned(&groups[index].uids).is_empty() { groups.remove(index); }
        let record = self.slots[entry.slot].take().expect("ProcessMap points to an empty slot");
        self.free_slots.push(entry.slot);
        while self.slots.last().map_or(false, Option::is_none) { self.slots.pop(); }
        let length = self.slots.len();
        self.free_slots.retain(|slot| *slot < length);
        // Do not retain a peak-sized backing array after ordinary process removal.
        if length < self.slots.capacity() / 3 { self.slots.shrink_to(length.max(8)); }
        if self.free_slots.len() < self.free_slots.capacity() / 3 {
            self.free_slots.shrink_to(self.free_slots.len().max(8));
        }
        if groups.len() < groups.capacity() / 3 { let length = groups.len(); groups.shrink_to(length.max(8)); }
        Some(*record)
    }
}

impl std::ops::Index<&ProcessKey> for ProcessRecordMap {
    type Output = ProcessRecord;
    fn index(&self, key: &ProcessKey) -> &Self::Output {
        self.get(key).expect("missing ProcessRecord")
    }
}
