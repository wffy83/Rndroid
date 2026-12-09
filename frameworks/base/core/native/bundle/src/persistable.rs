// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PersistableBundle.java
//   Copyright (C) 2014 The Android Open Source Project

//! Framework PersistableBundle adapter for SyncOperation and JobInfo/JobStore.
//!
//! libbinder owns non-null scalar storage. Framework retains ArrayMap order, null keys/values
//! and nested object references, which the C++ value-only API cannot represent. Neither
//! JobScheduler nor Sync contains a private persistence codec.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_persistable_bundle;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{BorrowedParcel, Parcel}, StatusCode};
use binder::unstable_api::{AParcel, AsNative};
use crate::native_bundle::Bundle;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::{Arc, Mutex}};

extern "C" {
    fn native_persistable_values_new() -> *mut c_void;
    fn native_persistable_values_copy(value: *const c_void) -> *mut c_void;
    fn native_persistable_values_drop(value: *mut c_void);
    fn native_persistable_values_erase(value: *mut c_void, key: *const u16, length: usize);
    fn native_persistable_values_put(value: *mut c_void, key: *const u16, length: usize,
        tag: i32, bits: i64, text: *const u16, text_length: usize);
    fn native_persistable_values_get(value: *const c_void, key: *const u16, length: usize,
        tag: i32, context: *mut c_void, text: extern "C" fn(*mut c_void, *const u16, usize)) -> i64;
    fn native_persistable_value_write(value: *const c_void, key: *const u16, length: usize,
        tag: i32, parcel: *mut AParcel) -> i32;
}

struct NativeValues(*mut c_void);
// Access is confined to the owning Map's short mutex loan; no pointer escapes.
unsafe impl Send for NativeValues {}
impl Drop for NativeValues { fn drop(&mut self) { unsafe { native_persistable_values_drop(self.0) } } }
impl Clone for NativeValues {
    fn clone(&self) -> Self { Self(unsafe { native_persistable_values_copy(self.0) }) }
}

/// A retrieved value, including Java null. Missing keys are represented by outer Option.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    String(String),
    Integer(i32),
    Long(i64),
    Double(f64),
    Boolean(bool),
    Bundle(PersistableBundle),
}
impl Value {
    fn class_name(&self) -> &'static str {
        match self {
            Self::Null => "null", Self::String(_) => "java.lang.String",
            Self::Integer(_) => "java.lang.Integer", Self::Long(_) => "java.lang.Long",
            Self::Double(_) => "java.lang.Double", Self::Boolean(_) => "java.lang.Boolean",
            Self::Bundle(_) => "android.os.PersistableBundle",
        }
    }
}

#[derive(Clone)]
enum Kind { Null, Scalar(i32), Bundle(PersistableBundle) }
#[derive(Clone)]
struct Entry { key: Option<String>, kind: Kind, slot: usize }
struct Map {
    values: NativeValues,
    entries: Vec<Entry>,
    capacity: usize,
}
impl Clone for Map {
    fn clone(&self) -> Self {
        Self { values: self.values.clone(), entries: self.entries.clone(),
            capacity: self.entries.len() }
    }
}
struct State {
    monitor: Arc<Monitor>,
    // mMap is null in a received Bundle until its actual initialize/finally commit.
    // A failed count/capacity prefix can retain mParcelledData and a nullable map.
    map: Option<Arc<Mutex<Map>>>,
    parcelled: Option<Bundle>,
}

/// A strong reference to the original mutable framework object. `clone` retains identity;
/// `shallow_copy` and `deep_copy` correspond to the two original BaseBundle copy operations.
#[derive(Clone)]
pub struct PersistableBundle(Arc<Mutex<State>>);
impl std::fmt::Debug for PersistableBundle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let size = state.map.as_ref().map(|map| map.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).entries.len());
        f.debug_struct("PersistableBundle").field("size", &size)
            .field("parcelled", &state.parcelled.is_some()).finish()
    }
}

impl crate::native_bundle::BaseBundleEquality for PersistableBundle {
    fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    fn definitely_empty(&self) -> bool {
        let state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &state.parcelled {
            Some(original) => original.is_empty(),
            None => state.map.as_ref().map_or(false, |map| map.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).entries.is_empty()),
        }
    }
    fn parcelled(&self) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcelled.is_some()
    }
    fn parcelled_equals(&self, other: &Self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let left = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcelled.clone();
        let right = other.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcelled.clone();
        Bundle::kindof_equals(left.as_ref(), right.as_ref())
    }
    fn map_equals(&self, other: &Self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let compare = |left: &Map, right: &Map| {
            if left.entries.len() != right.entries.len() { return false; }
            for entry in &left.entries {
                let Some(other) = right.entries.iter().find(|other| other.key == entry.key)
                    else { return false; };
                if !value_equals(left, right, entry, other) { return false; }
            }
            true
        };
        // Only original primitive Objects.equals and nested-PB object identity occur below
        // these native data loans; no creator, getter, callback or user comparison runs here.
        let left_map = self.map_reference()?;
        let right_map = other.map_reference()?;
        if Arc::ptr_eq(&left_map, &right_map) { return Ok(true); }
        if (Arc::as_ptr(&left_map) as usize) < (Arc::as_ptr(&right_map) as usize) {
            let left = left_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let right = right_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(compare(&left, &right))
        } else {
            let right = right_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let left = left_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(compare(&left, &right))
        }
    }
}

fn value_equals(left: &Map, right: &Map, a: &Entry, b: &Entry) -> bool {
    match (&a.kind, &b.kind) {
        (Kind::Null, Kind::Null) => true,
        (Kind::Bundle(a), Kind::Bundle(b)) => Arc::ptr_eq(&a.0, &b.0),
        (Kind::Scalar(left_tag), Kind::Scalar(right_tag)) if left_tag == right_tag => {
            // The C++ scalar getter borrows its local String16 during this synchronous
            // UTF-16 sink; no Rust owner-to-owner interface or value authority is added.
            // ABI-INTEROP: PersistableBundle::getString
            extern "C" fn text(output: *mut c_void, units: *const u16, length: usize) {
                unsafe { *output.cast::<Vec<u16>>() = std::slice::from_raw_parts(units, length).to_vec(); }
            }
            let left_key = storage_key(a.slot);
            let right_key = storage_key(b.slot);
            let mut left_text = Vec::<u16>::new();
            let mut right_text = Vec::<u16>::new();
            let left = unsafe { native_persistable_values_get(left.values.0,
                left_key.as_ptr(), left_key.len(), *left_tag, (&mut left_text as *mut Vec<u16>).cast(), text) };
            let right = unsafe { native_persistable_values_get(right.values.0,
                right_key.as_ptr(), right_key.len(), *right_tag, (&mut right_text as *mut Vec<u16>).cast(), text) };
            if *left_tag == 0 { return left_text == right_text; }
            if *left_tag == 8 {
                let canonical = |bits: i64| {
                    if f64::from_bits(bits as u64).is_nan() { 0x7ff8_0000_0000_0000_u64 }
                    else { bits as u64 }
                };
                return canonical(left) == canonical(right);
            }
            left == right
        },
        _ => false,
    }
}

fn hash(key: Option<&str>) -> i32 {
    key.map(|key| key.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))).unwrap_or(0)
}
extern "C" fn read_text(context: *mut c_void, units: *const u16, length: usize) {
    // Borrowed C++ String16 is copied before the synchronous callback returns.
    unsafe { *context.cast::<String>() = String::from_utf16_lossy(std::slice::from_raw_parts(units, length)); }
}

fn storage_key(slot: usize) -> Vec<u16> { slot.to_string().to_utf16_vec() }
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
#[cfg(target_os = "android")]
fn original_status(status: StatusCode) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(binder::Status::from(status))
}
impl Map {
    fn new() -> Self {
        Self { values: NativeValues(unsafe { native_persistable_values_new() }),
            entries: Vec::new(), capacity: 0 }
    }
    fn ensure_capacity(&mut self, capacity: usize) -> Result<(), std::collections::TryReserveError> {
        let capacity = self.capacity.max(capacity);
        self.entries.try_reserve_exact(capacity.saturating_sub(self.entries.len()))?;
        self.capacity = capacity;
        Ok(())
    }
    fn store(&mut self, slot: usize, value: Value) -> Kind {
        // Private scalar slots, not Android keys, keep distinct ArrayMap.append entries
        // distinct until its original validate; duplicate keys must not overwrite a prefix.
        let key = storage_key(slot);
        let (kind, bits, text) = match value {
            Value::Null => (Kind::Null, 0, Vec::new()),
            Value::String(value) => (Kind::Scalar(0), 0, value.to_utf16_vec()),
            Value::Integer(value) => (Kind::Scalar(1), i64::from(value), Vec::new()),
            Value::Long(value) => (Kind::Scalar(6), value, Vec::new()),
            Value::Double(value) => (Kind::Scalar(8), value.to_bits() as i64, Vec::new()),
            Value::Boolean(value) => (Kind::Scalar(9), i64::from(value), Vec::new()),
            Value::Bundle(value) => (Kind::Bundle(value), 0, Vec::new()),
        };
        unsafe {
            match &kind {
                Kind::Scalar(tag) => native_persistable_values_put(self.values.0,
                    key.as_ptr(), key.len(), *tag, bits, text.as_ptr(), text.len()),
                _ => native_persistable_values_erase(self.values.0, key.as_ptr(), key.len()),
            }
        }
        kind
    }
    fn put(&mut self, key: Option<String>, value: Value)
        -> Result<Option<Kind>, std::collections::TryReserveError> {
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            let kind = self.store(self.entries[index].slot, value);
            return Ok(Some(std::mem::replace(&mut self.entries[index].kind, kind)));
        }
        let size = self.entries.len();
        if size >= self.capacity {
            let capacity = if size >= 8 { size.saturating_add(size / 2) }
                else if size >= 4 { 8 } else { 4 };
            self.ensure_capacity(capacity)?;
        }
        let kind = self.store(size, value);
        let key_hash = hash(key.as_deref());
        let at = self.entries.iter().position(|entry| hash(entry.key.as_deref()) > key_hash)
            .unwrap_or(size);
        self.entries.insert(at, Entry { key, kind, slot: size });
        Ok(None)
    }
    fn append(&mut self, key: Option<String>, value: Value) {
        let slot = self.entries.len();
        let kind = self.store(slot, value);
        self.entries.push(Entry { key, kind, slot });
    }
    fn value(&self, entry: &Entry) -> Value {
        match &entry.kind {
            Kind::Null => Value::Null,
            Kind::Bundle(value) => Value::Bundle(value.clone()),
            Kind::Scalar(tag) => {
                let key = storage_key(entry.slot);
                let mut text = String::new();
                let bits = unsafe { native_persistable_values_get(self.values.0,
                    key.as_ptr(), key.len(), *tag, (&mut text as *mut String).cast(), read_text) };
                match tag {
                    0 => Value::String(text), 1 => Value::Integer(bits as i32),
                    6 => Value::Long(bits), 8 => Value::Double(f64::from_bits(bits as u64)),
                    9 => Value::Boolean(bits != 0), _ => unreachable!("private scalar tag"),
                }
            }
        }
    }
    fn duplicate_key(&self) -> Option<Option<String>> {
        for (index, entry) in self.entries.iter().enumerate() {
            if self.entries[..index].iter().any(|previous| previous.key == entry.key) {
                return Some(entry.key.clone());
            }
        }
        None
    }
}

impl Default for PersistableBundle { fn default() -> Self { Self::new() } }
impl PersistableBundle {
    /// # Safety
    /// raw is this original owner's live SDK-issued same-object handle.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn from_owner_reference(raw: *const std::ffi::c_void) -> Self {
        Arc::increment_strong_count(raw.cast::<Mutex<State>>());
        Self(Arc::from_raw(raw.cast::<Mutex<State>>()))
    }
    /// Lends the allocation to the SDK while the original JobInfo owns this bundle.
    #[cfg(native_framework_libcore)]
    pub(crate) fn as_owner_reference(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
    /// Issues one owned SDK lease of this allocation for an APP callback.
    #[cfg(native_framework_libcore)]
    pub(crate) fn as_reference(&self) -> native_application_abi::Reference {
        use persistable_ffi::{native_pb_release, native_pb_retain};
        // into_raw transfers one strong count to these callbacks for this same allocation.
        unsafe {
            native_application_abi::Reference::from_class_parts(
                Arc::into_raw(self.0.clone()).cast(), native_pb_retain, native_pb_release, native_application_abi::ReferenceClass::PERSISTABLE_BUNDLE)
        }
    }

    fn monitor(&self) -> Arc<Monitor> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).monitor.clone()
    }
    fn map_reference(&self) -> Result<Arc<Mutex<Map>>, CallbackFailure> {
        let map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map.clone();
        map.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn resident_map(&self) -> Result<Arc<Mutex<Map>>, CallbackFailure> {
        self.unparcel()?;
        self.map_reference()
    }

    /// Original strict boxed getters for persisted Sync/JobStore consumers. Shared
    /// BaseBundle owns CCE construction and both warnings; null is not a wrong type.
    pub fn get_boolean(&self, key: Option<&str>, default: bool) -> Result<bool, CallbackFailure> {
        match self.get(key)? {
            Some(Value::Boolean(value)) => return Ok(value),
            None | Some(Value::Null) => return Ok(default),
            Some(value) => crate::native_bundle::base_bundle_type_warning(key, value.class_name(),
                "Boolean", "java.lang.Boolean", || default.to_string())?,
        }
        Ok(default)
    }
    pub fn get_int(&self, key: Option<&str>, default: i32) -> Result<i32, CallbackFailure> {
        match self.get(key)? {
            Some(Value::Integer(value)) => return Ok(value),
            None | Some(Value::Null) => return Ok(default),
            Some(value) => crate::native_bundle::base_bundle_type_warning(key, value.class_name(),
                "Integer", "java.lang.Integer", || default.to_string())?,
        }
        Ok(default)
    }
    pub fn get_long(&self, key: Option<&str>, default: i64) -> Result<i64, CallbackFailure> {
        match self.get(key)? {
            Some(Value::Long(value)) => return Ok(value),
            None | Some(Value::Null) => return Ok(default),
            Some(value) => crate::native_bundle::base_bundle_type_warning(key, value.class_name(),
                "Long", "java.lang.Long", || default.to_string())?,
        }
        Ok(default)
    }
    pub fn get_persistable_bundle(&self, key: Option<&str>) -> Result<Option<Self>, CallbackFailure> {
        match self.get(key)? {
            Some(Value::Bundle(value)) => return Ok(Some(value)),
            None | Some(Value::Null) => return Ok(None),
            Some(value) => crate::native_bundle::base_bundle_type_warning(key, value.class_name(),
                "Bundle", "android.os.PersistableBundle", || "<null>".to_owned())?,
        }
        Ok(None)
    }
    /// Original BaseBundle.getString(key, default), including wrong-type warning and null rules.
    pub fn get_string(&self, key: Option<&str>, default: Option<&str>)
        -> Result<Option<String>, CallbackFailure> {
        let value = self.get(key)?;
        let class = match value {
            Some(Value::String(value)) => return Ok(Some(value)),
            None | Some(Value::Null) => return Ok(default.map(str::to_owned)),
            Some(Value::Integer(_)) => "java.lang.Integer",
            Some(Value::Long(_)) => "java.lang.Long",
            Some(Value::Double(_)) => "java.lang.Double",
            Some(Value::Boolean(_)) => "java.lang.Boolean",
            Some(Value::Bundle(_)) => "android.os.PersistableBundle",
        };
        crate::native_bundle::string_type_warning(key, class)?;
        Ok(default.map(str::to_owned))
    }
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(State { monitor: Arc::new(Monitor::new()),
            map: Some(Arc::new(Mutex::new(Map::new()))), parcelled: None })))
    }
    pub fn len(&self) -> Result<usize, CallbackFailure> {
        let map = self.resident_map()?;
        let size = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entries.len();
        Ok(size)
    }
    pub fn is_empty(&self) -> Result<bool, CallbackFailure> { self.len().map(|size| size == 0) }
    pub fn keys(&self) -> Result<Vec<Option<String>>, CallbackFailure> {
        let map = self.resident_map()?;
        let keys = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entries
            .iter().map(|entry| entry.key.clone()).collect();
        Ok(keys)
    }
    pub fn shallow_copy(&self) -> Result<Self, CallbackFailure> { self.copy(false) }
    pub fn deep_copy(&self) -> Result<Self, CallbackFailure> { self.copy(true) }
    fn copy(&self, deep: bool) -> Result<Self, CallbackFailure> {
        let monitor = self.monitor();
        let _monitor = monitor.enter();
        let (map, parcelled) = {
            let state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.map.clone(), state.parcelled.clone())
        };
        let map = if let Some(map) = map {
            let mut copy = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if deep {
                for entry in &mut copy.entries {
                    if let Kind::Bundle(value) = &entry.kind { entry.kind = Kind::Bundle(value.deep_copy()?); }
                }
            }
            Some(Arc::new(Mutex::new(copy)))
        } else { None };
        // BaseBundle copies the opaque body only after its map copy; each new Bundle
        // has its own retained Parcel at position zero, not a shared mutable cursor.
        let parcelled = parcelled.map(|parcel| parcel.copy_parcelled_for_base_bundle()).transpose()?;
        Ok(Self(Arc::new(Mutex::new(State {
            monitor: Arc::new(Monitor::new()), map, parcelled }))))
    }
    pub fn put(&self, key: Option<&str>, value: Value) -> Result<(), CallbackFailure> {
        let map = self.resident_map()?;
        let result = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(key.map(str::to_owned), value);
        let retired = result.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        drop(retired);
        Ok(())
    }
    pub fn get(&self, key: Option<&str>) -> Result<Option<Value>, CallbackFailure> {
        let map = self.resident_map()?;
        let map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(map.entries.iter().find(|entry| entry.key.as_deref() == key)
            .map(|entry| map.value(entry)))
    }
    pub fn entries(&self) -> Result<Vec<(Option<String>, Value)>, CallbackFailure> {
        let map = self.resident_map()?;
        let map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(map.entries.iter().map(|entry| (entry.key.clone(), map.value(entry))).collect())
    }

    fn decoded_value(value: crate::native_bundle::OriginalScalarValue) -> Result<Value, CallbackFailure> {
        use crate::native_bundle::OriginalScalarValue as Original;
        Ok(match value {
            Original::Null | Original::String(None) | Original::PersistableBundle(None) => Value::Null,
            Original::String(Some(text)) => Value::String(String::from_utf16(&text)
                .map_err(|_| unpaired("PersistableBundle non-Unicode scalar String projection"))?),
            Original::Integer(value) => Value::Integer(value),
            Original::Long(value) => Value::Long(value),
            Original::Double(value) => Value::Double(value),
            Original::Boolean(value) => Value::Boolean(value),
            Original::PersistableBundle(Some(value)) => Value::Bundle(Self::from_parcelled(value)),
            _ => return Err(unpaired("PersistableBundle value kind outside admitted basic values")),
        })
    }
    fn append_decoded(map: &Arc<Mutex<Map>>, key: Option<String>, value: Value, sorted: bool)
        -> Result<(), CallbackFailure> {
        let warning = {
            let mut map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !sorted {
                let result = map.put(key, value);
                drop(map);
                let retired = result.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                drop(retired);
                return Ok(());
            }
            let index = map.entries.len();
            if index >= map.capacity {
                drop(map);
                return Err(native_throwable_sdk::illegal_state_message(
                    Some(&"Array is full".to_utf16_vec())));
            }
            let current_hash = hash(key.as_deref());
            let last_hash = map.entries.last().map(|entry| hash(entry.key.as_deref()));
            if let Some(last_hash) = last_hash.filter(|last| *last > current_hash) {
                (current_hash, last_hash, index)
            } else {
                map.append(key, value);
                return Ok(());
            }
        };
        // Original ArrayMap.append warns then calls put. Keep its same original
        // monitor and decode cursor, but no native storage loan spans Log/Throwable.
        let cause = native_throwable_sdk::runtime_exception_message(
            Some(&"here".to_utf16_vec()));
        let (hash, last_hash, index) = warning;
        let message: Vec<u16> = format!(
            "New hash {hash} is before end of array hash {last_hash} at index {index}").to_utf16_vec();
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
            &"ArrayMap".to_utf16_vec(), &message,
            cause.uncaught().map_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE,
                |uncaught| uncaught.readout)) }
            .map_err(|error| crate::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())?;
        let result = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(key, value);
        let retired = result.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        drop(retired);
        Ok(())
    }
    fn unparcel(&self) -> Result<(), CallbackFailure> {
        let monitor = self.monitor();
        let _monitor = monitor.enter();
        let source = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcelled.clone();
        let Some(source) = source else { return Ok(()); };
        let entered = std::cell::Cell::new(false);
        let sorted = std::cell::Cell::new(true);
        let map = std::cell::RefCell::<Option<Arc<Mutex<Map>>>>::new(None);
        let result = source.unparcel_persistable_map(|count, is_sorted| {
            // Original negative count returns before allocation and try/finally.
            // It retains the same source/cursor and nullable existing mMap for retry.
            if count < 0 { return Ok(()); }
            sorted.set(is_sorted);
            let current = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map.clone();
            let current = current.unwrap_or_else(|| Arc::new(Mutex::new(Map::new())));
            let retired = {
                let mut map = current.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old = std::mem::take(&mut map.entries);
                let old_values = std::mem::replace(&mut map.values,
                    NativeValues(unsafe { native_persistable_values_new() }));
                let capacity = map.ensure_capacity(count as usize);
                (old, old_values, capacity)
            };
            let (old, old_values, capacity) = retired;
            drop(old); drop(old_values);
            capacity.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            *map.borrow_mut() = Some(current);
            entered.set(true);
            Ok(())
        }, |key, value| {
            let key = key.map(|key| String::from_utf16(&key)
                .map_err(|_| unpaired("PersistableBundle non-Unicode key projection"))).transpose()?;
            let value = Self::decoded_value(value)?;
            let map = map.borrow().as_ref().expect("nonnegative count initialized local map").clone();
            Self::append_decoded(&map, key, value, sorted.get())
        });
        if !entered.get() { return result; }
        let map = map.into_inner().expect("entered original decode");
        let result = result.and_then(|()| {
            if !sorted.get() { return Ok(()); }
            let duplicate = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).duplicate_key();
            if let Some(key) = duplicate {
                let message: Vec<u16> = format!("Duplicate key in ArrayMap: {}",
                    key.as_deref().unwrap_or("null")).to_utf16_vec();
                Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
            } else { Ok(()) }
        });
        // Original initializeFromParcelLocked finally publishes this local map and
        // retires mParcelledData for normal AND exceptional decoding. Do not cache errors.
        let retired = {
            let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.map.replace(map), state.parcelled.take())
        };
        drop(retired);
        // Framework-resident closure/drop code and the same PB Arc remain resident
        // through the complete error readout and guard destruction (Mapping L3).
        result
    }

    /// writeToParcel does not force a lazy map or inspect its values.
    pub fn write_nullable(parcel: &mut BorrowedParcel<'_>, value: Option<&Self>) -> Result<(), StatusCode> {
        let Some(value) = value else { return parcel.write(&-1i32); };
        let monitor = value.monitor();
        let monitor_guard = monitor.enter();
        let (original, map) = {
            let state = value.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.parcelled.clone(), state.map.clone())
        };
        if let Some(original) = original { return Bundle::write_nullable(parcel, Some(&original)); }
        drop(monitor_guard);
        let map = map.ok_or(StatusCode::UNEXPECTED_NULL)?;
        let count = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entries.len();
        if count == 0 { return parcel.write(&0i32); }
        let mut body = Parcel::new();
        body.borrowed().write(&i32::try_from(count).map_err(|_| StatusCode::BAD_VALUE)?)?;
        for index in 0..count {
            let entry = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entries
                .get(index).cloned().ok_or(StatusCode::BAD_INDEX)?;
            body.borrowed().write(&entry.key)?;
            match entry.kind {
                Kind::Null => body.borrowed().write(&-1i32)?,
                Kind::Bundle(value) => {
                    body.borrowed().write(&25i32)?;
                    Self::write_nullable(&mut body.borrowed(), Some(&value))?;
                },
                Kind::Scalar(tag) => {
                    body.borrowed().write(&tag)?;
                    let key = storage_key(entry.slot);
                    let map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    binder::binder_impl::status_result(unsafe {
                        native_persistable_value_write(map.values.0, key.as_ptr(), key.len(), tag,
                            body.borrowed().as_native_mut()) })?;
                },
            }
        }
        let length = body.borrowed_ref().get_data_size();
        parcel.write(&length)?;
        parcel.write(&0x4c44_4e42i32)?;
        parcel.append_from(body.borrowed_ref(), 0, length)
    }
    pub fn read_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        Bundle::read_nullable(parcel).map(|value| value.map(Self::from_parcelled))
    }
    /// Original nullable constructor: only envelope/body retention, no count/key/value read.
    pub fn read_nullable_original(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        Bundle::read_nullable_original(parcel).map(|value| value.map(Self::from_parcelled))
    }
    fn from_parcelled(opaque: Bundle) -> Self {
        Self(Arc::new(Mutex::new(State {
            monitor: Arc::new(Monitor::new()), map: None, parcelled: Some(opaque) })))
    }

    /// Original BaseBundle statistics forces this SAME object's map at getItemwiseMap.
    #[cfg(target_os = "android")]
    pub fn dump_stats(writer: &crate::native_indenting_print_writer::IndentingPrintWriter,
        value: Option<&Self>) -> Result<(), CallbackFailure> {
        writer.increase_indent()?;
        let Some(value) = value else {
            return writer.println(Some(&"[null]".to_utf16_vec()));
        };
        let map = value.resident_map()?;
        let mut index = 0;
        loop {
            // Original map.size is live after each recursive writer callback.
            let entry = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .entries.get(index).cloned();
            let Some(entry) = entry else { break; };
            let units = entry.key.as_deref().map(|key| key.to_utf16_vec());
            let large = crate::native_bundle_object::dump_value_stats(writer, units.as_deref(), |parcel| {
                let result = (|| -> Result<(), StatusCode> {
                    match &entry.kind {
                        Kind::Null => parcel.write(&-1_i32),
                        Kind::Bundle(bundle) => {
                            parcel.write(&25_i32)?;
                            Self::write_nullable(parcel, Some(bundle))
                        },
                        Kind::Scalar(tag) => {
                            parcel.write(tag)?;
                            let key = storage_key(entry.slot);
                            let map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            binder::binder_impl::status_result(unsafe { native_persistable_value_write(
                                map.values.0, key.as_ptr(), key.len(), *tag, parcel.as_native_mut()) })
                        },
                    }
                })();
                result.map_err(original_status)
            })?;
            if large { if let Kind::Bundle(bundle) = entry.kind { Self::dump_stats(writer, Some(&bundle))?; } }
            index += 1;
        }
        writer.decrease_indent()?;
        Ok(())
    }
}

pub mod xml;
mod persistable_ffi;
