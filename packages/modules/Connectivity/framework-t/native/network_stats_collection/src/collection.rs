// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.net.NetworkStatsCollection's mutable ArrayMap and unified ANET stream.
use super::history::NetworkStatsHistory;
use super::identity::IdentitySet;
use super::{Failure, Reader, UsageData, Writer};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct Key {
    ident: Arc<Mutex<IdentitySet>>,
    uid: i32,
    set: i32,
    tag: i32,
    // Original Key caches Objects.hash at construction, even if ident is later mutated.
    hash: i32,
}
impl Key {
    fn new(ident: Arc<Mutex<IdentitySet>>, uid: i32, set: i32, tag: i32) -> Self {
        let ident_hash = ident.lock().unwrap().hash();
        let hash = [ident_hash, uid, set, tag]
            .iter()
            .fold(1_i32, |h, &v| h.wrapping_mul(31).wrapping_add(v));
        Self {
            ident,
            uid,
            set,
            tag,
            hash,
        }
    }
    fn equals(&self, other: &Self) -> bool {
        if self.hash != other.hash
            || self.uid != other.uid
            || self.set != other.set
            || self.tag != other.tag
        {
            return false;
        }
        ident_equals(&self.ident, &other.ident)
    }
}

/// Original mutable NetworkStatsCollection state, held behind an opaque owner lease.
pub struct NetworkStatsCollection {
    // ArrayMap iteration is by cached signed key hash, then insertion order on collisions.
    stats: Vec<(Key, NetworkStatsHistory)>,
    bucket_duration: i64,
    pub start: i64,
    pub end: i64,
    pub total_bytes: i64,
    pub dirty: bool,
}
impl NetworkStatsCollection {
    pub(crate) fn try_snapshot(&self) -> Result<Self, Failure> {
        let mut stats = Vec::new();
        stats
            .try_reserve(self.stats.len())
            .map_err(|_| Failure::Allocation)?;
        for (key, history) in &self.stats {
            stats.push((key.clone(), history.try_clone()?));
        }
        Ok(Self {
            stats,
            bucket_duration: self.bucket_duration,
            start: self.start,
            end: self.end,
            total_bytes: self.total_bytes,
            dirty: self.dirty,
        })
    }
    pub(crate) fn new(bucket_duration: i64) -> Self {
        Self {
            stats: Vec::new(),
            bucket_duration,
            start: i64::MAX,
            end: i64::MIN,
            total_bytes: 0,
            dirty: false,
        }
    }
    pub(crate) fn reset(&mut self) {
        self.stats.clear();
        self.start = i64::MAX;
        self.end = i64::MIN;
        self.total_bytes = 0;
        self.dirty = false;
    }
    fn index_of(&self, key: &Key) -> Result<usize, usize> {
        let first = self
            .stats
            .partition_point(|(existing, _)| existing.hash < key.hash);
        let mut i = first;
        while i < self.stats.len() && self.stats[i].0.hash == key.hash {
            if self.stats[i].0.equals(key) {
                return Ok(i);
            }
            i += 1;
        }
        Err(i)
    }
    fn find_or_create_history(&mut self, key: Key) -> Result<usize, Failure> {
        match self.index_of(&key) {
            Ok(i) => {
                if self.stats[i].1.duration != self.bucket_duration {
                    self.stats[i].1 =
                        NetworkStatsHistory::resample(&self.stats[i].1, self.bucket_duration)?;
                }
                Ok(i)
            }
            Err(i) => {
                self.stats.try_reserve(1).map_err(|_| Failure::Allocation)?;
                self.stats
                    .insert(i, (key, NetworkStatsHistory::new(self.bucket_duration)));
                Ok(i)
            }
        }
    }
    fn note(&mut self, start: i64, end: i64, bytes: i64) {
        self.start = self.start.min(start);
        self.end = self.end.max(end);
        self.total_bytes = self.total_bytes.wrapping_add(bytes);
        self.dirty = true;
    }
    #[allow(clippy::too_many_arguments)] // Original key, interval and five-counter entry.
    pub(crate) fn record_data(
        &mut self,
        ident: Arc<Mutex<IdentitySet>>,
        uid: i32,
        set: i32,
        tag: i32,
        start: i64,
        end: i64,
        data: UsageData,
    ) -> Result<(), Failure> {
        let index = self.find_or_create_history(Key::new(ident, uid, set, tag))?;
        let history = &mut self.stats[index].1;
        history.record_data(start, end, data)?;
        let history_start = history.start();
        let history_end = history.end();
        self.note(
            history_start,
            history_end,
            data.rx_bytes.wrapping_add(data.tx_bytes),
        );
        Ok(())
    }
    pub(crate) fn record_history(
        &mut self,
        key: Key,
        history: &NetworkStatsHistory,
    ) -> Result<(), Failure> {
        if history.len() == 0 {
            return Ok(());
        }
        // Original noteRecordedHistory runs before finding/creating the target history.
        self.note(history.start(), history.end(), history.total_bytes());
        match self.index_of(&key) {
            Ok(i) => self.stats[i].1.record_entire_history(history),
            Err(i) => {
                self.stats.try_reserve(1).map_err(|_| Failure::Allocation)?;
                // The key/target are inserted before recording, preserving partial mutation.
                self.stats
                    .insert(i, (key, NetworkStatsHistory::new(history.duration)));
                self.stats[i].1.record_entire_history(history)
            }
        }
    }
    pub(crate) fn record_collection(&mut self, other: &Self) -> Result<(), Failure> {
        for (key, value) in &other.stats {
            self.record_history(key.clone(), value)?;
        }
        Ok(())
    }
    pub(crate) fn summary_total(
        &self,
        template: *const c_void,
        now: i64,
    ) -> Result<UsageData, Failure> {
        // Recorder passes DEVICE access, so every UID is accessible. getTotal(null)
        // later excludes tagged entries, while getSummary still evaluates their histories.
        let mut total = UsageData::default();
        for (key, history) in &self.stats {
            let matched = key.ident.lock().unwrap().any_matches(template)?;
            if !matched || key.set >= 1000 {
                continue;
            }
            let value = history.values_for_summary(now)?;
            if key.tag != 0 {
                continue;
            }
            total.rx_bytes = total.rx_bytes.wrapping_add(value.rx_bytes);
            total.rx_packets = total.rx_packets.wrapping_add(value.rx_packets);
            total.tx_bytes = total.tx_bytes.wrapping_add(value.tx_bytes);
            total.tx_packets = total.tx_packets.wrapping_add(value.tx_packets);
            total.operations = total.operations.wrapping_add(value.operations);
        }
        Ok(total)
    }
    pub(crate) fn read_into(
        input: &mut Reader,
        mut commit: impl FnMut(Key, NetworkStatsHistory) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let magic = input.i32()?;
        if magic != 0x414e4554 {
            return Err(Failure::Protocol(format!("unexpected magic: {}", magic)));
        }
        let version = input.i32()?;
        if version != 16 {
            return Err(Failure::Protocol(format!(
                "unexpected version: {}",
                version
            )));
        }
        let ident_size = input.i32()?;
        for _ in 0..ident_size {
            let ident = Arc::new(Mutex::new(IdentitySet::read(input)?));
            let size = input.i32()?;
            for _ in 0..size {
                let uid = input.i32()?;
                let set = input.i32()?;
                let tag = input.i32()?;
                let key = Key::new(ident.clone(), uid, set, tag);
                let history = NetworkStatsHistory::read(input)?;
                // One completed history is committed immediately, not after whole-file parse.
                commit(key, history)?;
            }
        }
        Ok(())
    }
    fn write_groups(
        &self,
    ) -> Result<Vec<(Arc<Mutex<IdentitySet>>, i32, usize, Vec<Key>)>, Failure> {
        let mut groups: Vec<(Arc<Mutex<IdentitySet>>, i32, usize, Vec<Key>)> = Vec::new();
        for (index, (key, _)) in self.stats.iter().enumerate() {
            let hash = key.ident.lock().unwrap().hash();
            if let Some((_, _, _, keys)) =
                groups.iter_mut().find(|(ident, candidate_hash, _, _)| {
                    *candidate_hash == hash && ident_equals(ident, &key.ident)
                })
            {
                keys.try_reserve(1).map_err(|_| Failure::Allocation)?;
                keys.push(key.clone());
            } else {
                groups.try_reserve(1).map_err(|_| Failure::Allocation)?;
                let mut keys = Vec::new();
                keys.try_reserve(1).map_err(|_| Failure::Allocation)?;
                keys.push(key.clone());
                groups.push((key.ident.clone(), hash, index, keys));
            }
        }
        // HashMap keySet walks buckets; keys within each bucket retain insertion order.
        let mut capacity = 16_usize;
        while groups.len() > capacity * 3 / 4 {
            capacity *= 2;
        }
        groups.sort_unstable_by_key(|(_, hash, first_index, _)| {
            let h = *hash as u32;
            (((h ^ (h >> 16)) as usize) & (capacity - 1), *first_index)
        });
        Ok(groups)
    }
    pub(crate) fn write_from(
        collection: &Arc<Mutex<Self>>,
        output: &mut Writer,
    ) -> Result<(), Failure> {
        // Java first groups the existing key objects, then looks each history up when
        // its turn arrives. Keep the grouping fixed while releasing the data lock for
        // every OutputStream callback; a later key's history is read only at its turn.
        let groups = collection.lock().unwrap().write_groups()?;
        output.i32(0x414e4554)?;
        output.i32(16)?;
        output.i32(groups.len() as i32)?;
        for (ident, _, _, keys) in groups {
            IdentitySet::write_live(&ident, output)?;
            output.i32(keys.len() as i32)?;
            for key in keys {
                output.i32(key.uid)?;
                output.i32(key.set)?;
                output.i32(key.tag)?;
                let history = {
                    let state = collection.lock().unwrap();
                    state
                        .index_of(&key)
                        .ok()
                        .map(|index| state.stats[index].1.try_clone())
                        .transpose()?
                }
                .ok_or(Failure::NullPointerNoMessage)?;
                history.write(output)?;
            }
        }
        Ok(())
    }
    pub(crate) fn remove_uids(&mut self, uids: &[i32]) -> Result<(), Failure> {
        // Copy the key list before migration so inserted UID_REMOVED keys are not revisited.
        let mut known_keys = Vec::new();
        known_keys
            .try_reserve(self.stats.len())
            .map_err(|_| Failure::Allocation)?;
        known_keys.extend(self.stats.iter().map(|(key, _)| key.clone()));
        for key in known_keys {
            if !uids.contains(&key.uid) {
                continue;
            }
            let Ok(i) = self.index_of(&key) else { continue; };
            if key.tag == 0 {
                let source = self.stats[i].1.try_clone()?;
                let target_key = Key::new(key.ident.clone(), -4, 0, 0);
                let target = self.find_or_create_history(target_key)?;
                self.stats[target].1.record_entire_history(&source)?;
            }
            if let Ok(i) = self.index_of(&key) {
                self.stats.remove(i);
            }
            self.dirty = true;
        }
        Ok(())
    }
    pub(crate) fn remove_history_before(&mut self, cutoff: i64) -> Result<(), Failure> {
        let mut known_keys = Vec::new();
        known_keys
            .try_reserve(self.stats.len())
            .map_err(|_| Failure::Allocation)?;
        known_keys.extend(self.stats.iter().map(|(key, _)| key.clone()));
        for key in known_keys {
            let Ok(i) = self.index_of(&key) else { continue; };
            if self.stats[i].1.start() > cutoff {
                continue;
            }
            self.stats[i].1.remove_buckets_starting_before(cutoff)?;
            if self.stats[i].1.len() == 0 {
                self.stats.remove(i);
            }
            self.dirty = true;
        }
        Ok(())
    }
}
fn ident_equals(left: &Arc<Mutex<IdentitySet>>, right: &Arc<Mutex<IdentitySet>>) -> bool {
    if Arc::ptr_eq(left, right) {
        return true;
    }
    if Arc::as_ptr(left) < Arc::as_ptr(right) {
        left.lock().unwrap().equals(&right.lock().unwrap())
    } else {
        right.lock().unwrap().equals(&left.lock().unwrap())
    }
}
