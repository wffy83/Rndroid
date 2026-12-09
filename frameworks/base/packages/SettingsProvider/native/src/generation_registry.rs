// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SettingsProvider's original GenerationRegistry. Every operation is performed
//! under the enclosing SettingsRegistry/AuthorityState lock, including mutation
//! before observer publication. This object must never be constructed in clients.

use native_memory_int_array_client::{Error, MemoryIntArray, MAX_SIZE};
use std::collections::BTreeMap;

const TYPE_SHIFT: u32 = 28;
const TYPE_GLOBAL: u32 = 0;
const TYPE_SYSTEM: u32 = 1;
const TYPE_SECURE: u32 = 2;
const TYPE_CONFIG: u32 = 4;
const UNSET: &str = "";

/// The exact three values exported in the original Settings call result.
pub struct GenerationData {
    /// Same backing object retained by the provider; IPC produces a read-only mapping.
    pub array: MemoryIntArray,
    /// Atomic integer slot allocated for the setting name or unset-settings bucket.
    pub index: i32,
    /// Generation captured under the provider's original authority lock.
    pub generation: i32,
}

#[derive(Default)]
pub(crate) struct GenerationRegistry {
    stores: BTreeMap<u32, MemoryIntArray>,
    indices: BTreeMap<u32, BTreeMap<String, i32>>,
    number_of_stores: i32,
}

impl GenerationRegistry {
    pub fn config_data(&mut self, prefix: &str, maximum: i32)
        -> Result<Option<GenerationData>, Error> {
        self.add_generation_data(TYPE_CONFIG << TYPE_SHIFT, prefix, maximum)
    }

    pub fn increment_config(&mut self, namespace: &str) -> Result<(), Error> {
        self.increment_generation(TYPE_CONFIG << TYPE_SHIFT, namespace)
    }

    /// `maximum` is captured from UserManager by the enclosing provider, using
    /// the original clamp((maxUsers + 2) * 2 + 2, 8, 38) construction formula.
    pub fn add_generation_data(&mut self, key: u32, name: &str, maximum: i32)
        -> Result<Option<GenerationData>, Error> {
        let key = normalize_global(key);
        if let std::collections::btree_map::Entry::Vacant(entry) = self.stores.entry(key) {
            if self.number_of_stores >= maximum { return Ok(None); }
            match MemoryIntArray::new(MAX_SIZE) {
                Ok(array) => {
                    entry.insert(array);
                    self.number_of_stores += 1;
                }
                Err(error @ Error::Io { .. }) => {
                    log::error!(target: "GenerationRegistry", "Error creating generation tracker: {error}");
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
        }
        let array = self.stores.get(&key).expect("created generation backing store").clone();
        let result = (|| {
            let map = self.indices.entry(key).or_default();
            let index = match map.get(name) {
                Some(index) => *index,
                None => {
                    let mut free = None;
                    for index in 0..array.size()? {
                        if array.get(index)? == 0 { free = Some(index); break; }
                    }
                    let Some(index) = free else { return Ok(None); };
                    array.set(index, 1)?;
                    map.insert(name.to_owned(), index);
                    index
                }
            };
            Ok(Some(GenerationData { generation: array.get(index)?, array, index }))
        })();
        match result {
            Err(error @ Error::Io { .. }) => {
                log::error!(target: "GenerationRegistry", "Error adding generation data: {error}");
                self.destroy_backing_store(key)?;
                Ok(None)
            }
            other => other,
        }
    }

    pub fn add_generation_data_for_unset(&mut self, key: u32, maximum: i32)
        -> Result<Option<GenerationData>, Error> {
        self.add_generation_data(key, UNSET, maximum)
    }

    pub fn increment_generation(&mut self, key: u32, name: &str) -> Result<(), Error> {
        if key >> TYPE_SHIFT == TYPE_CONFIG {
            // GenerationRegistry indexes a config namespace prefix, not every key.
            let prefix = format!("{}/", name.split('/').next().unwrap_or(""));
            self.increment_internal(key, &prefix)
        } else {
            self.increment_internal(key, name)
        }
    }

    pub fn increment_generation_for_unset(&mut self, key: u32) -> Result<(), Error> {
        if key >> TYPE_SHIFT == TYPE_CONFIG { return Ok(()); }
        self.increment_internal(key, UNSET)
    }

    fn increment_internal(&mut self, key: u32, name: &str) -> Result<(), Error> {
        let key = normalize_global(key);
        let Some(array) = self.stores.get(&key) else { return Ok(()); };
        let Some(index) = self.indices.get(&key).and_then(|map| map.get(name)).copied()
            else { return Ok(()); };
        let result = array.get(index).and_then(|value| array.set(index, value.wrapping_add(1)));
        match result {
            Err(error @ Error::Io { .. }) => {
                log::error!(target: "GenerationRegistry", "Error updating generation id: {error}");
                self.destroy_backing_store(key)
            }
            other => other,
        }
    }

    pub fn on_user_removed(&mut self, user: u32) -> Result<(), Error> {
        for kind in [TYPE_SECURE, TYPE_SYSTEM] {
            let key = (kind << TYPE_SHIFT) | user;
            if self.indices.contains_key(&key) {
                self.destroy_backing_store(key)?;
                self.indices.remove(&key);
                self.number_of_stores -= 1;
            }
        }
        Ok(())
    }

    fn destroy_backing_store(&mut self, key: u32) -> Result<(), Error> {
        if let Some(array) = self.stores.get(&key) {
            match array.close() {
                Err(error @ Error::Io { .. }) => {
                    log::error!(target: "GenerationRegistry", "Cannot close generation memory array: {error}");
                }
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            // The original IO-error destruction deliberately leaves the index map
            // and allocation counter intact; only user removal changes those.
            self.stores.remove(&key);
        }
        Ok(())
    }
}

fn normalize_global(key: u32) -> u32 {
    if key >> TYPE_SHIFT == TYPE_GLOBAL { 0 } else { key }
}
