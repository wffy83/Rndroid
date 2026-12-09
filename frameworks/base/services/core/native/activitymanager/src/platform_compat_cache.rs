// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/PlatformCompatCache.java
// Copyright (C) 2021 The Android Open Source Project

//! Original AMS PlatformCompatCache local-owner branch, with its same three class entries.
use super::process::{ProcessCompatSource, ProcessRecordCreationInfo};
use native_framework::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

const IDS: [i64; 3] = [136_274_596, 136_219_221, 183_972_877];
static INSTANCE: Mutex<Option<Arc<PlatformCompatCache>>> = Mutex::new(None);

struct PlatformCompatCache {
    // Same original PlatformCompat allocation. Entries bind inward weakly to it;
    // the original static class reference and process-start source retain it outward.
    source: Arc<dyn ProcessCompatSource>,
    entries: Vec<Arc<CacheItem>>,
}
struct CacheItem {
    change: i64,
    source: Weak<dyn ProcessCompatSource>,
    monitor: Monitor,
    values: Mutex<BTreeMap<String, (bool, Weak<ProcessRecordCreationInfo>)>>,
}
fn fields<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn is_change_enabled(index: usize, app: &Arc<ProcessRecordCreationInfo>,
    source: &Arc<dyn ProcessCompatSource>) -> Result<bool, CallbackFailure> {
    // Like the original lazy class assignment, a constructor failure does not publish
    // sPlatformCompatCache. Already registered listener objects are not rolled back.
    let existing = fields(&INSTANCE).clone();
    let cache = match existing {
        Some(cache) => cache,
        None => {
            let mut entries = Vec::with_capacity(IDS.len());
            for change in IDS {
                let item = Arc::new(CacheItem { change, source: Arc::downgrade(source),
                    monitor: Monitor::new(), values: Mutex::new(BTreeMap::new()) });
                let listener_item = Arc::clone(&item);
                source.register_oom_change_listener(change,
                    Arc::new(move |package| listener_item.on_change(package)))?;
                entries.push(item);
            }
            let cache = Arc::new(PlatformCompatCache { source: Arc::clone(source), entries });
            let previous = fields(&INSTANCE).replace(Arc::clone(&cache));
            drop(previous);
            cache
        }
    };
    // Original singleton owner identity compares the allocation, not a Rust vtable.
    assert!(std::ptr::eq(Arc::as_ptr(&cache.source) as *const (), Arc::as_ptr(source) as *const ()),
        "PlatformCompatCache original local owner changed");
    cache.entries[index].is_enabled(app)
}

impl CacheItem {
    fn is_enabled(&self, app: &Arc<ProcessRecordCreationInfo>) -> Result<bool, CallbackFailure> {
        let _cache = self.monitor.enter();
        let cached = fields(&self.values).get(&app.package_name).cloned();
        if let Some((value, previous)) = cached {
            if previous.upgrade().as_ref().map_or(false, |previous| Arc::ptr_eq(previous, app)) {
                return Ok(value);
            }
        }
        self.fetch(app)
    }
    fn fetch(&self, app: &Arc<ProcessRecordCreationInfo>) -> Result<bool, CallbackFailure> {
        let source = self.source.upgrade()
            .expect("PlatformCompat CacheItem lost its original class/LocalService root");
        let enabled = source.oom_change_enabled(self.change, app)?;
        let previous = fields(&self.values).insert(app.package_name.clone(),
            (enabled, Arc::downgrade(app)));
        drop(previous);
        Ok(enabled)
    }
    fn on_change(&self, package: &str) {
        let _cache = self.monitor.enter();
        let previous = fields(&self.values).get(package).cloned();
        if let Some((_, app)) = previous {
            match app.upgrade() {
                Some(app) => {
                    if let Err(error) = self.fetch(&app) { std::panic::panic_any(error); }
                },
                None => { fields(&self.values).remove(package); },
            }
        }
    }
}
