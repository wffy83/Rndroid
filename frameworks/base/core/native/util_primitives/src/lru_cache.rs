// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LruCache.java
//   Copyright (C) 2011 The Android Open Source Project

//! Complete android.util.LruCache.java over the original Core LinkedHashMap.
//! map / member / same inherited access-order table and Nodes / cache DROP.
//! callbacks / member / actual declaring-class state and code / cache DROP,
//! after map retirement. Inputs/results independently retain the SAME values.
//! monitor / member / original reentrant object monitor / final cache borrower.
//! No cache-side hash table, snapshot lookup or object identity is introduced.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{
    native_java_lang_string::value::SharedUtf16,
    native_string_builder::StringBuilder,
};
use crate::native_linked_hash_map::{Key, LinkedMap};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};

/// Same original Android failure, without changing its identity or catch facts.
pub type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original subclass's five virtual methods and immutable declaring name.
/// The base defaults below are the original LruCache implementations. The two
/// text methods dispatch each input's actual Object.toString only on its original
/// negative-size branch; they do not preformat, guess classes or register types.
pub trait Callbacks<K: Key, V>: Sized {
    /// Original getClass().getName() text, retained by this actual declaration.
    fn class_name(&self) -> &[u16];
    /// Actual key's virtual String.valueOf projection; None means null text.
    fn key_text(&self, key: &K) -> Result<Option<SharedUtf16>>;
    /// Actual value's virtual String.valueOf projection; None means null text.
    fn value_text(&self, value: &V) -> Result<Option<SharedUtf16>>;
    /// Original public nonfinal resize; the default executes the base body.
    fn resize(&self, cache: &LruCache<K, V, Self>, max_size: i32) -> Result<()> {
        cache.resize_base(max_size)
    }
    /// Original public nonfinal trimToSize, including calls from base methods.
    fn trim_to_size(&self, cache: &LruCache<K, V, Self>, max_size: i32) -> Result<()> {
        cache.trim_to_size_base(max_size)
    }
    /// Original cache miss hook, called after the method's monitor acquisition ends.
    fn create(&self, _cache: &LruCache<K, V, Self>, _key: &K) -> Result<Option<Arc<V>>> {
        Ok(None)
    }
    /// Original removal/replacement hook, outside this method's synchronized block.
    fn entry_removed(
        &self,
        _cache: &LruCache<K, V, Self>,
        _evicted: bool,
        _key: &K,
        _old_value: &Arc<V>,
        _new_value: Option<&Arc<V>>,
    ) -> Result<()> {
        Ok(())
    }
    /// Original sizeOf default; overridden implementations see the SAME objects.
    fn size_of(&self, _cache: &LruCache<K, V, Self>, _key: &K, _value: &V) -> Result<i32> {
        Ok(1)
    }
}

struct Fields {
    size: i32,
    max_size: i32,
    put_count: i32,
    create_count: i32,
    eviction_count: i32,
    hit_count: i32,
    miss_count: i32,
}

/// The same original cache object, including its reentrant object monitor.
/// Arc<V> is supplied by the actual value constructor, never allocated per put;
/// Core node-value clones only increment that original resident counter.
pub struct LruCache<K, V, C> {
    map: LinkedMap<K, Arc<V>>,
    fields: Mutex<Fields>,
    monitor: Monitor,
    callbacks: C,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn null(message: &[u16]) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(message))
}
const NULL_KEY: &[u16] = &[107, 101, 121, 32, 61, 61, 32, 110, 117, 108, 108];
const NULL_PUT: &[u16] = &[
    107, 101, 121, 32, 61, 61, 32, 110, 117, 108, 108, 32, 124, 124, 32, 118, 97, 108, 117, 101,
    32, 61, 61, 32, 110, 117, 108, 108,
];
const MAX_SIZE: &[u16] = &[109, 97, 120, 83, 105, 122, 101, 32, 60, 61, 32, 48];
const NEGATIVE: &[u16] = &[
    78, 101, 103, 97, 116, 105, 118, 101, 32, 115, 105, 122, 101, 58, 32,
];
const INCONSISTENT: &[u16] = &[
    46, 115, 105, 122, 101, 79, 102, 40, 41, 32, 105, 115, 32, 114, 101, 112, 111, 114, 116, 105,
    110, 103, 32, 105, 110, 99, 111, 110, 115, 105, 115, 116, 101, 110, 116, 32, 114, 101, 115,
    117, 108, 116, 115, 33,
];

impl<K: Key, V, C: Callbacks<K, V>> LruCache<K, V, C> {
    /// Original positive-size constructor and the actual statically bound class.
    pub fn new(max_size: i32, callbacks: C) -> Result<Self> {
        if max_size <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                MAX_SIZE,
            )));
        }
        Ok(Self {
            // Every stored value is Arc<V>, whose Clone has no virtual callback.
            map: unsafe { LinkedMap::new(0, true) },
            fields: Mutex::new(Fields {
                size: 0,
                max_size,
                put_count: 0,
                create_count: 0,
                eviction_count: 0,
                hit_count: 0,
                miss_count: 0,
            }),
            monitor: Monitor::new(),
            callbacks,
        })
    }
    /// Same original monitor for synchronized(cache) and Thread.holdsLock(cache).
    /// Borrowing it neither creates a second monitor nor retains a cache cycle.
    pub fn monitor(&self) -> &Monitor {
        &self.monitor
    }
    /// Original virtual resize entry on this same actual declaring object.
    pub fn resize(&self, max_size: i32) -> Result<()> {
        self.callbacks.resize(self, max_size)
    }
    /// Original base resize body, also used by a subclass's super.resize call.
    /// It commits maxSize under the monitor, then calls virtual trimToSize.
    pub fn resize_base(&self, max_size: i32) -> Result<()> {
        if max_size <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                MAX_SIZE,
            )));
        }
        {
            let _monitor = self.monitor.enter();
            lock(&self.fields).max_size = max_size;
        }
        self.trim_to_size(max_size)
    }
    /// Original get, including creation outside its monitor and conflict restore.
    pub fn get(&self, key: Option<&K>) -> Result<Option<Arc<V>>> {
        let key = key.ok_or_else(|| null(NULL_KEY))?;
        {
            let _monitor = self.monitor.enter();
            if let Some(value) = self.map.get(key)? {
                let mut fields = lock(&self.fields);
                fields.hit_count = fields.hit_count.wrapping_add(1);
                return Ok(Some(value));
            }
            let mut fields = lock(&self.fields);
            fields.miss_count = fields.miss_count.wrapping_add(1);
        }
        let Some(created) = self.callbacks.create(self, key)? else {
            return Ok(None);
        };
        let previous = {
            let _monitor = self.monitor.enter();
            {
                let mut fields = lock(&self.fields);
                fields.create_count = fields.create_count.wrapping_add(1);
            }
            let previous = self.map.put(key.clone(), created.clone())?;
            if let Some(previous) = &previous {
                self.map.put(key.clone(), previous.clone())?;
            } else {
                // Java compound assignment captures its left operand BEFORE
                // the virtual sizeOf; a reentrant change does not replace it.
                let old_size = lock(&self.fields).size;
                let size = self.safe_size_of(key, &created)?;
                lock(&self.fields).size = old_size.wrapping_add(size);
            }
            previous
        };
        if let Some(previous) = previous {
            self.callbacks
                .entry_removed(self, false, key, &created, Some(&previous))?;
            Ok(Some(previous))
        } else {
            let max_size = lock(&self.fields).max_size;
            self.trim_to_size(max_size)?;
            Ok(Some(created))
        }
    }
    /// Original putCount/size/put/old-size prefix and unlocked removal callback.
    pub fn put(&self, key: Option<&K>, value: Option<&Arc<V>>) -> Result<Option<Arc<V>>> {
        let (Some(key), Some(value)) = (key, value) else {
            return Err(null(NULL_PUT));
        };
        let previous = {
            let _monitor = self.monitor.enter();
            let old_size = {
                let mut fields = lock(&self.fields);
                fields.put_count = fields.put_count.wrapping_add(1);
                fields.size
            };
            let size = self.safe_size_of(key, value)?;
            lock(&self.fields).size = old_size.wrapping_add(size);
            let previous = self.map.put(key.clone(), value.clone())?;
            if let Some(previous) = &previous {
                let old_size = lock(&self.fields).size;
                let size = self.safe_size_of(key, previous)?;
                lock(&self.fields).size = old_size.wrapping_sub(size);
            }
            previous
        };
        if let Some(previous) = &previous {
            self.callbacks
                .entry_removed(self, false, key, previous, Some(value))?;
        }
        let max_size = lock(&self.fields).max_size;
        self.trim_to_size(max_size)?;
        Ok(previous)
    }
    /// Original virtual trimToSize entry, including base get/put/resize/evictAll.
    pub fn trim_to_size(&self, max_size: i32) -> Result<()> {
        self.callbacks.trim_to_size(self, max_size)
    }
    /// Original eviction loop, also the exact super.trimToSize body. Each victim
    /// survives removal, sizing and unlocked entryRemoved; no field guard crosses
    /// any virtual method.
    pub fn trim_to_size_base(&self, max_size: i32) -> Result<()> {
        loop {
            let (key, value) = {
                let _monitor = self.monitor.enter();
                let size = lock(&self.fields).size;
                if size < 0 || (self.map.is_empty() && size != 0) {
                    return Err(self.inconsistent_size()?);
                }
                if size <= max_size {
                    return Ok(());
                }
                let Some((key, value)) = self.map.eldest() else {
                    return Ok(());
                };
                self.map.remove(&key)?;
                let old_size = lock(&self.fields).size;
                let amount = self.safe_size_of(&key, &value)?;
                {
                    let mut fields = lock(&self.fields);
                    fields.size = old_size.wrapping_sub(amount);
                    fields.eviction_count = fields.eviction_count.wrapping_add(1);
                }
                (key, value)
            };
            self.callbacks
                .entry_removed(self, true, &key, &value, None)?;
        }
    }
    /// Original remove; only an actual present entry is sized and notified.
    pub fn remove(&self, key: Option<&K>) -> Result<Option<Arc<V>>> {
        let key = key.ok_or_else(|| null(NULL_KEY))?;
        let previous = {
            let _monitor = self.monitor.enter();
            let previous = self.map.remove(key)?;
            if let Some(previous) = &previous {
                let old_size = lock(&self.fields).size;
                let amount = self.safe_size_of(key, previous)?;
                lock(&self.fields).size = old_size.wrapping_sub(amount);
            }
            previous
        };
        if let Some(previous) = &previous {
            self.callbacks
                .entry_removed(self, false, key, previous, None)?;
        }
        Ok(previous)
    }
    fn safe_size_of(&self, key: &K, value: &V) -> Result<i32> {
        let size = self.callbacks.size_of(self, key, value)?;
        if size >= 0 {
            return Ok(size);
        }
        let builder = StringBuilder::new().map_err(super::builder_failure)?;
        builder
            .append_utf16(Some(NEGATIVE))
            .map_err(super::builder_failure)?;
        let text = self.callbacks.key_text(key)?;
        builder
            .append_utf16(text.as_ref().map(|value| value.as_slice()))
            .map_err(super::builder_failure)?;
        builder.append_char(61).map_err(super::builder_failure)?;
        let text = self.callbacks.value_text(value)?;
        builder
            .append_utf16(text.as_ref().map(|value| value.as_slice()))
            .map_err(super::builder_failure)?;
        let text = builder.string_value().map_err(super::builder_failure)?;
        Err(native_throwable_sdk::illegal_state_message(Some(&text)))
    }
    fn inconsistent_size(&self) -> Result<CallbackFailure> {
        let builder = StringBuilder::new().map_err(super::builder_failure)?;
        builder
            .append_utf16(Some(self.callbacks.class_name()))
            .map_err(super::builder_failure)?;
        builder
            .append_utf16(Some(INCONSISTENT))
            .map_err(super::builder_failure)?;
        let text = builder.string_value().map_err(super::builder_failure)?;
        Ok(native_throwable_sdk::illegal_state_message(Some(&text)))
    }
    /// Original trimToSize(-1), including zero-size entries.
    pub fn evict_all(&self) -> Result<()> {
        self.trim_to_size(-1)
    }
    fn read<R>(&self, read: impl FnOnce(&Fields) -> R) -> R {
        let _monitor = self.monitor.enter();
        read(&lock(&self.fields))
    }
    /// Original synchronized current size.
    pub fn size(&self) -> i32 {
        self.read(|fields| fields.size)
    }
    /// Original synchronized capacity.
    pub fn max_size(&self) -> i32 {
        self.read(|fields| fields.max_size)
    }
    /// Original synchronized hit count.
    pub fn hit_count(&self) -> i32 {
        self.read(|fields| fields.hit_count)
    }
    /// Original synchronized miss count.
    pub fn miss_count(&self) -> i32 {
        self.read(|fields| fields.miss_count)
    }
    /// Original synchronized completed-create count.
    pub fn create_count(&self) -> i32 {
        self.read(|fields| fields.create_count)
    }
    /// Original synchronized attempted-put count.
    pub fn put_count(&self) -> i32 {
        self.read(|fields| fields.put_count)
    }
    /// Original synchronized eviction count.
    pub fn eviction_count(&self) -> i32 {
        self.read(|fields| fields.eviction_count)
    }
    /// Original synchronized new LinkedHashMap(map), using the same live source
    /// iterator and actual objects. The copy has insertion order, not access order.
    pub fn snapshot(&self) -> Result<LinkedMap<K, Arc<V>>> {
        let _monitor = self.monitor.enter();
        self.map.copy()
    }
    /// Original synchronized String.format with the original default FORMAT locale.
    pub fn to_string(&self) -> Result<SharedUtf16> {
        let _monitor = self.monitor.enter();
        let (max_size, hits, misses) = {
            let fields = lock(&self.fields);
            (fields.max_size, fields.hit_count, fields.miss_count)
        };
        let accesses = hits.wrapping_add(misses);
        let rate = if accesses == 0 {
            0
        } else {
            hits.wrapping_mul(100).wrapping_div(accesses)
        };
        const PATTERN: &[u16] = &[
            76, 114, 117, 67, 97, 99, 104, 101, 91, 109, 97, 120, 83, 105, 122, 101, 61, 37, 100,
            44, 104, 105, 116, 115, 61, 37, 100, 44, 109, 105, 115, 115, 101, 115, 61, 37, 100, 44,
            104, 105, 116, 82, 97, 116, 101, 61, 37, 100, 37, 37, 93,
        ];
        let units = native_core_oj::native_formatter_string_argument::format_default_integers(
            PATTERN,
            &[Some(max_size), Some(hits), Some(misses), Some(rate)],
        )?;
        Ok(Arc::new(units))
    }
}
