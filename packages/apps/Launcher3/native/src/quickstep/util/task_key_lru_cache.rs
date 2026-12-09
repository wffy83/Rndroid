// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher-owned TaskKeyLruCache, ordered from least to most recently accessed.
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct CacheKey {
    pub id: i32,
    pub user: i32,
    pub windowing_mode: i32,
    pub last_active_time: i64,
}
impl CacheKey {
    // The original TaskKey's base Intent/component are never read by this cache.
    // Store only its comparison fields since TaskInfo and its other data can retire.
    pub fn from_task(info: &native_task_organizer_sdk::TaskInfo) -> Self {
        Self { id: info.task_id(), user: info.user_id(), windowing_mode: info.windowing_mode(),
            last_active_time: info.last_active_time() }
    }
}

struct Entry<T> { key: CacheKey, package: Option<Vec<u16>>, value: Arc<T> }

type PendingLoads = Mutex<BTreeMap<i32, Weak<TaskLoad>>>;

/// The cache version shared by concurrent loads of the same task image.
pub(crate) struct TaskLoad {
    key: CacheKey,
    package: Option<Vec<u16>>,
    current: AtomicBool,
    pending: Weak<PendingLoads>,
}

impl TaskLoad {
    pub(crate) fn is_current(&self) -> bool {
        self.current.load(Ordering::Acquire)
    }

    fn invalidate(&self) {
        self.current.store(false, Ordering::Release);
    }
}

impl Drop for TaskLoad {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.upgrade() {
            let mut pending = pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pending.get(&self.key.id).is_some_and(|load| std::ptr::eq(load.as_ptr(), self)) {
                pending.remove(&self.key.id);
            }
        }
    }
}

pub struct TaskKeyLruCache<T> {
    entries: Mutex<VecDeque<Entry<T>>>,
    max_size: i32,
    monitor: Monitor,
    pending: Arc<PendingLoads>,
}
impl<T> TaskKeyLruCache<T> {
    pub fn new(max_size: i32) -> Self {
        Self { entries: Mutex::new(VecDeque::new()), max_size, monitor: Monitor::new(),
            pending: Arc::new(Mutex::new(BTreeMap::new())) }
    }

    pub(crate) fn begin_load(&self, key: CacheKey, package: Option<Vec<u16>>) -> Arc<TaskLoad> {
        let _monitor = self.monitor.enter();
        let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = pending.get(&key.id).and_then(Weak::upgrade);
        if let Some(load) = previous.as_ref() {
            if load.is_current() && load.key == key && load.package == package {
                return load.clone();
            }
            load.invalidate();
        }
        let load = Arc::new(TaskLoad {
            key, package, current: AtomicBool::new(true), pending: Arc::downgrade(&self.pending),
        });
        pending.insert(key.id, Arc::downgrade(&load));
        drop(pending);
        drop(previous);
        load
    }

    fn invalidate_task_load(&self, id: i32) {
        let load = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id).and_then(|load| load.upgrade());
        if let Some(load) = load {
            load.invalidate();
        }
    }

    fn invalidate_loads(&self, predicate: impl Fn(&TaskLoad) -> bool) {
        let loads: Vec<_> = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().filter_map(Weak::upgrade).collect();
        for load in loads {
            if predicate(&load) {
                load.invalidate();
            }
        }
    }

    pub fn evict_all(&self) {
        let _monitor = self.monitor.enter();
        self.invalidate_loads(|_| true);
        self.clear_entries_locked();
    }

    pub(crate) fn discard_pending_loads(&self) {
        let _monitor = self.monitor.enter();
        self.invalidate_loads(|_| true);
    }

    pub(crate) fn clear_entries(&self) {
        let _monitor = self.monitor.enter();
        self.clear_entries_locked();
    }

    fn clear_entries_locked(&self) {
        let retired = std::mem::take(&mut *self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
    }

    pub fn remove_task_id(&self, task_id: i32) {
        let _monitor = self.monitor.enter();
        self.invalidate_task_load(task_id);
        self.remove_locked(task_id);
    }

    fn remove_locked(&self, id: i32) {
        let retired = {
            let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|entry| entry.key.id == id).and_then(|index| entries.remove(index))
        };
        drop(retired);
    }

    pub(crate) fn get_for_load(&self, load: &TaskLoad) -> Option<Arc<T>> {
        let _monitor = self.monitor.enter();
        if !load.is_current() { return None; }
        let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = entries.iter().position(|entry| entry.key.id == load.key.id)?;
        let entry = entries.remove(index).expect("same cache entry under its monitor");
        if entry.key == load.key {
            let value = entry.value.clone();
            entries.push_back(entry);
            Some(value)
        } else {
            drop(entries);
            drop(entry);
            None
        }
    }

    pub(crate) fn put_from_load(&self, load: &TaskLoad, value: Arc<T>) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if !load.is_current() { return Ok(false); }
        let (previous, eldest) = {
            let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = if let Some(index) = entries.iter().position(|entry| entry.key.id == load.key.id) {
                entries.remove(index)
            } else {
                entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                None
            };
            entries.push_back(Entry { key: load.key, package: load.package.clone(), value });
            let eldest = if entries.len() as i64 > i64::from(self.max_size) { entries.pop_front() } else { None };
            (previous, eldest)
        };
        drop(previous);
        drop(eldest);
        Ok(true)
    }

    pub fn update_if_already_in_cache(&self, task_id: i32, value: Arc<T>) {
        let _monitor = self.monitor.enter();
        self.invalidate_task_load(task_id);
        let retired = {
            let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(index) = entries.iter().position(|entry| entry.key.id == task_id) else { return; };
            let mut entry = entries.remove(index).expect("same cache entry under its monitor");
            let retired = std::mem::replace(&mut entry.value, value);
            entries.push_back(entry);
            retired
        };
        drop(retired);
    }

    pub(crate) fn discard_pending_package_loads(&self, package: &[u16], user: i32) {
        let _monitor = self.monitor.enter();
        self.invalidate_loads(|load| load.key.user == user && load.package.as_deref() == Some(package));
    }

    pub fn remove_all_matching_package(&self, package: &[u16], user: i32) {
        let _monitor = self.monitor.enter();
        let mut ids: Vec<_> = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().filter(|entry| entry.key.user == user && entry.package.as_deref() == Some(package))
            .map(|entry| entry.key.id).collect();
        ids.sort_unstable();
        for id in ids { self.remove_locked(id); }
    }
}
