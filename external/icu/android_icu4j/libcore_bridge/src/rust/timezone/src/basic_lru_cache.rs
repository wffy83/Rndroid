// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! timezone.internal.BasicLruCache's get/create path. No Java collection compatibility layer.
use std::{collections::VecDeque, sync::{Arc, Mutex}};

pub(crate) struct BasicLruCache<K, V> {
    capacity: usize,
    entries: Mutex<VecDeque<(K, Arc<V>)>>,
}

impl<K: Eq + Clone, V> BasicLruCache<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "maxSize <= 0");
        Self { capacity, entries: Mutex::new(VecDeque::new()) }
    }

    pub(crate) fn get<E>(&self, key: &K, create: impl FnOnce() -> Result<Option<Arc<V>>, E>)
        -> Result<Option<Arc<V>>, E> {
        {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = entries.iter().position(|(present, _)| present == key) {
                let entry = entries.remove(index).expect("entry just found");
                let result = entry.1.clone();
                entries.push_back(entry);
                return Ok(Some(result));
            }
        }
        // Original create runs outside the monitor; concurrent equal-key creations may both
        // return their own immutable value. Do not coalesce them or cache a null/error result.
        let result = create()?;
        if let Some(value) = &result {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = entries.iter().position(|(present, _)| present == key) {
                entries.remove(index);
            }
            entries.push_back((key.clone(), value.clone()));
            while entries.len() > self.capacity { entries.pop_front(); }
        }
        Ok(result)
    }
}
