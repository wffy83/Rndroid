/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1995, 2013, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! Original Properties instance used by LogManager and System; string entries and byte load.
//! The reentrant this monitor covers load and read callbacks; the short table lock never does.
#![allow(missing_docs)]
use native_monitor_client::Monitor;
use crate::native_properties_abi::{Failure, LoadResult, Mutation, Read, Value};
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};
mod load;
/// # Safety
/// Borrowed live Properties/context, synchronous non-unwinding callback. No mutable table
/// borrow spans the callback; this is the original Properties.this, not another wrapper lock.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_properties_with_monitor(
    properties: *const c_void,
    context: *mut c_void,
    action: unsafe extern "C" fn(*mut c_void) -> Mutation,
) -> Mutation {
    let properties = &*properties.cast::<Properties>();
    properties.with_monitor(|| action(context))
}
pub(crate) struct Properties {
    monitor: Monitor,
    entries: Mutex<HashMap<Vec<u16>, Arc<Vec<u16>>>>,
    defaults: Option<Arc<Properties>>,
}
pub(crate) fn value(value: Option<Arc<Vec<u16>>>) -> Value {
    match value {
        None => Value {
            units: ptr::null(),
            length: 0,
            reference: ptr::null(),
        },
        Some(value) => Value {
            units: value.as_ptr(),
            length: value.len(),
            reference: Arc::into_raw(value).cast(),
        },
    }
}
impl Properties {
    pub(crate) fn new(defaults: Option<Arc<Self>>) -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            entries: Mutex::new(HashMap::new()),
            defaults,
        })
    }

    pub(crate) fn with_monitor<R>(&self, operation: impl FnOnce() -> R) -> R {
        let _monitor = self.monitor.enter();
        operation()
    }

    pub(crate) fn own(&self, key: &[u16]) -> Option<Arc<Vec<u16>>> {
        let _monitor = self.monitor.enter();
        self.entries.lock().unwrap().get(key).cloned()
    }
    pub(crate) fn get(&self, key: &[u16]) -> Option<Arc<Vec<u16>>> {
        // getProperty is NOT synchronized: super.get releases this monitor BEFORE the
        // defaults call. Holding both child and parent monitors here changes the lock graph.
        self.own(key).or_else(|| {
            self.defaults
                .as_ref()
                .and_then(|defaults| defaults.get(key))
        })
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn defaults(&self) -> Option<&Self> {
        self.defaults.as_deref()
    }

    pub(crate) fn clear(&self) {
        let _monitor = self.monitor.enter();
        self.entries.lock().unwrap().clear();
    }

    pub(crate) fn contains_key(&self, key: &[u16]) -> bool {
        let _monitor = self.monitor.enter();
        self.entries.lock().unwrap().contains_key(key)
    }

    pub(crate) fn put(&self, key: Option<&[u16]>, input: Option<&[u16]>)
        -> Result<Option<Arc<Vec<u16>>>, i32> {
        let _monitor = self.monitor.enter();
        let input = input.ok_or(1)?;
        let key = key.ok_or(2)?;
        let mut copy = Vec::new();
        copy.try_reserve_exact(input.len()).map_err(|_| 3)?;
        copy.extend_from_slice(input);
        let copy = Arc::new(copy);
        let mut entries = self.entries.lock().unwrap();
        if let Some(previous) = entries.get_mut(key) {
            return Ok(Some(std::mem::replace(previous, copy)));
        }
        let mut key_copy = Vec::new();
        key_copy.try_reserve_exact(key.len()).map_err(|_| 3)?;
        entries.try_reserve(1).map_err(|_| 3)?;
        key_copy.extend_from_slice(key);
        entries.insert(key_copy, copy);
        Ok(None)
    }

    pub(crate) fn remove(&self, key: Option<&[u16]>) -> Result<Option<Arc<Vec<u16>>>, i32> {
        let _monitor = self.monitor.enter();
        let key = key.ok_or(2)?;
        Ok(self.entries.lock().unwrap().remove(key))
    }
}

fn mutation(result: Result<Option<Arc<Vec<u16>>>, i32>) -> Mutation {
    match result {
        Ok(previous) => Mutation { code: 0, previous: value(previous) },
        Err(code) => Mutation { code, previous: value(None) },
    }
}

#[no_mangle]
pub extern "C" fn native_properties_create() -> *const c_void {
    Arc::into_raw(Properties::new(None)).cast()
}
/// # Safety
/// Defaults is null or a live original Properties owner; one reference is retained.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_properties_create_with_defaults(
    defaults: *const c_void,
) -> *const c_void {
    let defaults = if defaults.is_null() {
        None
    } else {
        Arc::increment_strong_count(defaults.cast::<Properties>());
        Some(Arc::from_raw(defaults.cast::<Properties>()))
    };
    Arc::into_raw(Properties::new(defaults)).cast()
}
/// # Safety
/// The original owner handle remains live throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_properties_retain(properties: *const c_void) {
    Arc::increment_strong_count(properties.cast::<Properties>());
}
/// # Safety
/// Consumes one live original owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_properties_release(properties: *const c_void) {
    drop(Arc::from_raw(properties.cast::<Properties>()));
}
/// # Safety
/// properties is borrowed live; key is a non-null readable UTF-16 span.
#[no_mangle]
pub unsafe extern "C" fn native_properties_get(
    properties: *const c_void,
    key: *const u16,
    length: usize,
) -> Value {
    let properties = &*properties.cast::<Properties>();
    let key = std::slice::from_raw_parts(key, length);
    value(properties.get(key))
}
/// # Safety
/// Live owner and non-null UTF-16 key. Looks only in the original Hashtable, not defaults.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_properties_get_own(
    properties: *const c_void,
    key: *const u16,
    length: usize,
) -> Value {
    value((*properties.cast::<Properties>()).own(std::slice::from_raw_parts(key, length)))
}
/// # Safety
/// Live owner and non-null UTF-16 key. Inherited Hashtable.containsKey is a LOCAL query.
#[no_mangle]
pub unsafe extern "C" fn native_properties_contains_key(
    properties: *const c_void,
    key: *const u16,
    length: usize,
) -> bool {
    let properties = &*properties.cast::<Properties>();
    properties.contains_key(std::slice::from_raw_parts(key, length))
}
/// # Safety
/// Live owner; null or readable key/value spans. Returns an owned previous value to release.
#[no_mangle]
pub unsafe extern "C" fn native_properties_put(
    properties: *const c_void,
    key: *const u16,
    key_length: usize,
    input: *const u16,
    value_length: usize,
) -> Mutation {
    let properties = &*properties.cast::<Properties>();
    let key = (!key.is_null()).then(|| std::slice::from_raw_parts(key, key_length));
    let input = (!input.is_null()).then(|| std::slice::from_raw_parts(input, value_length));
    mutation(properties.put(key, input))
}
/// # Safety
/// Live owner, null or readable key. Defaults are never removed or changed.
#[no_mangle]
pub unsafe extern "C" fn native_properties_remove(
    properties: *const c_void,
    key: *const u16,
    length: usize,
) -> Mutation {
    let properties = &*properties.cast::<Properties>();
    let key = (!key.is_null()).then(|| std::slice::from_raw_parts(key, length));
    mutation(properties.remove(key))
}
/// # Safety
/// Consumes an acquired value reference; an absent result is also allowed.
#[no_mangle]
pub unsafe extern "C" fn native_properties_value_release(value: Value) {
    if !value.reference.is_null() {
        drop(Arc::from_raw(value.reference.cast::<Vec<u16>>()));
    }
}
/// # Safety
/// reference is null or a live immutable value reference acquired from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_properties_value_retain(reference: *const c_void) -> Value {
    if reference.is_null() {
        return value(None);
    }
    Arc::increment_strong_count(reference.cast::<Vec<u16>>());
    value(Some(Arc::from_raw(reference.cast::<Vec<u16>>())))
}
/// # Safety
/// properties and the caller-owned input stay live; read obeys its synchronous ABI and never
/// unwinds. It may reenter this same Properties owner. No stream ownership/close is transferred.
#[no_mangle]
pub unsafe extern "C" fn native_properties_load(
    properties: *const c_void,
    context: *mut c_void,
    read: Read,
) -> LoadResult {
    let properties = &*properties.cast::<Properties>();
    let _lock = properties.monitor.enter();
    let result = load::load(context, read, |key, value| {
        let value = Arc::new(value);
        let mut entries = properties.entries.lock().unwrap();
        if !entries.contains_key(&key) {
            entries
                .try_reserve(1)
                .map_err(|_| load::Error::Allocation)?;
        }
        entries.insert(key, value);
        Ok(())
    });
    let code = match result {
        Ok(()) => 0,
        Err(load::Error::Read(failure)) => return LoadResult { code: 1, failure },
        Err(load::Error::Malformed) => 2,
        Err(load::Error::Bounds) => 3,
        Err(load::Error::Allocation) => 4,
        Err(load::Error::ReaderContract) => 5,
    };
    LoadResult {
        code,
        failure: Failure::success(),
    }
}
