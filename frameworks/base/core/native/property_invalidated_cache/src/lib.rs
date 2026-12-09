// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/PropertyInvalidatedCache.java
// Copyright (C) 2019 The Android Open Source Project

//! Framework PropertyInvalidatedCache owner, shared across the process's loaded images.
//!
//! The byte-key/value C boundary covers callers using the original default refresh operation.
//! Query-specific equality and recomputation remain with the original Framework consumer.
//! Custom refresh and full dump surfaces are not implemented by this boundary yet.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_property_invalidated_cache;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_system_properties_values_owner;

use hashlink::LinkedHashMap;
use std::any::Any;
use once_cell::sync::Lazy;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
#[cfg(native_framework_libcore)]
pub(crate) use crate::native_system_properties_write::Error as PropertyWriteError;
#[cfg(not(native_framework_libcore))]
pub(crate) use native_system_properties_write::{Error as PropertyWriteError, WriteResult};

mod auto_corker;
#[cfg(native_framework_libcore)]
pub(crate) use auto_corker::AutoCorker;

extern "C" {
    fn native_property_cache_read(name: *const c_char, handle: *mut *const c_void) -> i64;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Java monitors have no poisoning state; a failed query does not poison later readers.
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[derive(Default)]
struct Statistics {
    hits: u64,
    misses: u64,
    clears: u64,
    skips: [u64; 4],
    high_water_mark: usize,
    overflows: u64,
}

#[derive(Default)]
struct State {
    values: LinkedHashMap<Vec<u8>, CachedValue>,
    last_nonce: i64,
    statistics: Statistics,
}

// The original generic cache stores its result object, not a serialized replacement.
// Byte-only legacy readers retain their representation; PackageManager uses this same
// entry/nonce/LRU for the original typed PackageInfo allocation.
#[derive(Clone)]
enum CachedValue {
    Bytes(Arc<Vec<u8>>),
    Object(Arc<dyn Any + Send + Sync>),
}

impl State {
    fn clear(&mut self) {
        self.values.clear();
        self.statistics.clears += 1;
    }
}

struct Cache {
    property: CString,
    name: CString,
    capacity: usize,
    property_handle: AtomicPtr<c_void>,
    disabled: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct Global {
    disabled_names: BTreeSet<CString>,
    caches: Vec<Weak<Cache>>,
}

#[derive(Default)]
struct Corks {
    counts: BTreeMap<CString, i32>,
    invalidations: BTreeMap<CString, u64>,
    suppressed: BTreeMap<CString, u64>,
}

static GLOBAL: Lazy<Mutex<Global>> = Lazy::new(|| Mutex::new(Global::default()));
static CORKS: Lazy<Mutex<Corks>> = Lazy::new(|| Mutex::new(Corks::default()));
// Like NoPreloadHolder, random initialization is deferred until the first invalidation.
static NEXT_NONCE: Lazy<AtomicI64> = Lazy::new(|| AtomicI64::new(rand::random()));

/// Original PropertyInvalidatedCache.onTrimMemory, preserving live cache identities.
pub fn on_trim_memory() {
    let caches: Vec<_> = lock(&GLOBAL).caches.iter().filter_map(Weak::upgrade).collect();
    for cache in caches { lock(&cache.state).clear(); }
}

fn reserved(nonce: i64) -> bool {
    (0..=3).contains(&nonce)
}

impl Cache {
    fn clear_entries(&self) {
        lock(&self.state).clear();
    }

    fn nonce(&self) -> i64 {
        let mut handle = self.property_handle.load(Ordering::SeqCst) as *const c_void;
        let value = unsafe { native_property_cache_read(self.property.as_ptr(), &mut handle) };
        // libc property handles live for the process lifetime; concurrent first lookups may
        // publish the same handle. An absent property is looked up again on the next query.
        if !handle.is_null() {
            self.property_handle
                .store(handle as *mut c_void, Ordering::SeqCst);
        }
        value
    }

    fn query<E>(
        &self,
        key: &[u8],
        bypass: bool,
        recompute: impl FnOnce() -> Result<Option<CachedValue>, E>,
    ) -> Result<Option<CachedValue>, E> {
        let mut nonce = if self.disabled.load(Ordering::SeqCst) {
            1
        } else {
            self.nonce()
        };
        if bypass {
            nonce = 3;
        }
        if reserved(nonce) {
            if !self.disabled.load(Ordering::SeqCst) {
                lock(&self.state).statistics.skips[nonce as usize] += 1;
            }
            return recompute();
        }
        {
            let mut state = lock(&self.state);
            if nonce != state.last_nonce {
                state.clear();
                state.last_nonce = nonce;
            } else if let Some(value) = state.values.to_back(key).cloned() {
                state.statistics.hits += 1;
                // The default refresh returns the identical object, with no second nonce read.
                return Ok(Some(value));
            }
        }
        let result = recompute()?;
        let mut state = lock(&self.state);
        // Do not re-read the property here: the original compares against the nonce observed
        // by this cache instance. Concurrent misses may both compute and the last insert wins.
        if state.last_nonce == nonce {
            if let Some(value) = &result {
                state.values.insert(key.to_vec(), value.clone());
                state.statistics.high_water_mark =
                    state.statistics.high_water_mark.max(state.values.len());
                if state.values.len() > self.capacity {
                    state.values.pop_front();
                    state.statistics.overflows += 1;
                }
            }
        }
        state.statistics.misses += 1;
        Ok(result)
    }
}

/// Original generic object query, inside the same Framework artifact as this cache.
///
/// # Safety
/// The allocating cache handle stays borrowed through the call. Every query for this
/// instance/key uses the same result type; recompute is synchronous and cannot release
/// the cache. Neither cache nor field locks are held across recomputation.
#[cfg(not(native_framework_libcore))]
pub unsafe fn query_object_from_handle<T: Any + Send + Sync, E>(
    cache: *const c_void, key: &[u8], bypass: bool,
    recompute: impl FnOnce() -> Result<Option<Arc<T>>, E>,
) -> Result<Option<Arc<T>>, E> {
    query_object(&*cache.cast::<Cache>(), key, bypass, recompute)
}

fn query_object<T: Any + Send + Sync, E>(cache: &Cache, key: &[u8], bypass: bool,
    recompute: impl FnOnce() -> Result<Option<Arc<T>>, E>) -> Result<Option<Arc<T>>, E> {
    cache.query(key, bypass, || {
        recompute().map(|value| value.map(|value| CachedValue::Object(value)))
    }).map(|value| value.map(|value| match value {
        CachedValue::Object(value) => value.downcast::<T>()
            .unwrap_or_else(|_| panic!("one cache query key changed its result type")),
        CachedValue::Bytes(_) => panic!("one cache query key changed its result representation"),
    }))
}

#[cfg(native_framework_libcore)]
pub(crate) enum QueryError<E> {
    Recompute(E),
    Protocol(i32),
}

/// One registered cache in this process's original PropertyInvalidatedCache owner.
#[cfg(native_framework_libcore)]
pub(crate) struct PropertyInvalidatedCache(Arc<Cache>);

#[cfg(native_framework_libcore)]
impl PropertyInvalidatedCache {
    pub(crate) fn new(property: &str, name: &str, capacity: usize) -> Result<Self, std::ffi::NulError> {
        Ok(Self::register(&CString::new(property)?, &CString::new(name)?, capacity))
    }

    pub(crate) fn register(property: &CStr, name: &CStr, capacity: usize) -> Self {
        Self(register_cache(property, name, capacity))
    }

    pub(crate) fn clear(&self) {
        self.0.clear_entries();
    }

    pub(crate) fn query<E>(&self, key: &[u8], bypass: bool,
        recompute: impl FnOnce() -> Result<Option<Vec<u8>>, E>)
        -> Result<Option<Vec<u8>>, QueryError<E>> {
        match self.0.query(key, bypass, || {
            recompute().map(|value| value.map(|bytes| CachedValue::Bytes(Arc::new(bytes))))
        }).map_err(QueryError::Recompute)? {
            Some(CachedValue::Bytes(value)) => Ok(Some(value.as_ref().clone())),
            None => Ok(None),
            Some(CachedValue::Object(_)) => Err(QueryError::Protocol(-3)),
        }
    }

    pub(crate) fn query_object<T: Any + Send + Sync, E>(&self, key: &[u8], bypass: bool,
        recompute: impl FnOnce() -> Result<Option<Arc<T>>, E>) -> Result<Option<Arc<T>>, E> {
        query_object(&self.0, key, bypass, recompute)
    }
}

#[cfg(native_framework_libcore)]
impl Drop for PropertyInvalidatedCache {
    fn drop(&mut self) {
        unregister_cache(&self.0);
    }
}

fn read_nonce(property: &CStr) -> i64 {
    let mut handle = std::ptr::null();
    unsafe { native_property_cache_read(property.as_ptr(), &mut handle) }
}

fn set_nonce(property: &CStr, nonce: i64) -> Result<(), PropertyWriteError> {
    let mut first_failure = None;
    for attempt in 0..5 {
        #[cfg(target_os="android")]
        let result=crate::native_system_properties_values_owner::SystemProperties::set_nonce(property,nonce);
        #[cfg(not(target_os="android"))]
        let result=native_system_properties_write::set_nonce(property,nonce);
        if let Err(error) = result {
            if first_failure.is_none() { first_failure = Some(error); }
        } else {
            if attempt > 0 {
                crate::native_log_output::warning(
                    crate::native_log_output::MAIN,
                    "PropertyInvalidatedCache",
                    &format!("Nonce set after {attempt} tries"),
                );
            }
            return Ok(());
        }
        // Also sleep after the fifth failure, as the original setter does.
        // Original ignores InterruptedException, including after the fifth failed attempt.
        // Use the shared Thread sleep so the original interrupt flag is consumed as well.
        let _ = native_thread_client::sleep(200, 0);
    }
    Err(first_failure.expect("five failed property writes retain the first exception"))
}

fn invalidate_locked(property: &CStr, corks: &mut Corks) -> Result<(), PropertyWriteError> {
    if read_nonce(property) == 1 {
        return Ok(());
    }
    let nonce = loop {
        let value = NEXT_NONCE.fetch_add(1, Ordering::SeqCst);
        if !reserved(value) {
            break value;
        }
    };
    set_nonce(property, nonce)?;
    *corks.invalidations.entry(property.to_owned()).or_default() += 1;
    Ok(())
}

// Safety contract for all exports is in include/native_property_invalidated_cache.h. Property
// and cache names are valid terminated strings; handles and callbacks live through each call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// Both names must be valid terminated strings for this call. Release the returned handle once.
pub unsafe extern "C" fn native_property_cache_create(
    property: *const c_char,
    name: *const c_char,
    capacity: usize,
) -> *const c_void {
    Arc::into_raw(register_cache(CStr::from_ptr(property), CStr::from_ptr(name), capacity)).cast()
}

fn register_cache(property: &CStr, name: &CStr, capacity: usize) -> Arc<Cache> {
    let cache = Arc::new(Cache {
        property: property.to_owned(),
        name: name.to_owned(),
        capacity,
        property_handle: AtomicPtr::new(std::ptr::null_mut()),
        disabled: AtomicBool::new(false),
        state: Mutex::new(State::default()),
    });
    let mut global = lock(&GLOBAL);
    if global.disabled_names.contains(&cache.name) {
        cache.disabled.store(true, Ordering::SeqCst);
        lock(&cache.state).clear();
    }
    global.caches.retain(|entry| entry.strong_count() != 0);
    global.caches.push(Arc::downgrade(&cache));
    cache
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The handle must be live, exclusively owned by the releaser, and have no outstanding queries.
pub unsafe extern "C" fn native_property_cache_release(cache: *const c_void) {
    let cache = Arc::from_raw(cache.cast::<Cache>());
    unregister_cache(&cache);
}

fn unregister_cache(cache: &Arc<Cache>) {
    let mut global = lock(&GLOBAL);
    global
        .caches
        .retain(|entry| entry.as_ptr() != Arc::as_ptr(cache) && entry.strong_count() != 0);
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// Borrow the original live instance; its owner must retain it throughout the call.
pub unsafe extern "C" fn native_property_cache_clear(cache: *const c_void) {
    // PropertyInvalidatedCache.clear does not change lastNonce or the shared property.
    (*cache.cast::<Cache>()).clear_entries();
}

#[cfg(not(native_framework_libcore))]
pub type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize, u8) -> i32;
#[cfg(not(native_framework_libcore))]
pub type Recompute = unsafe extern "C" fn(*mut c_void, Emit, *mut c_void) -> i32;

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The handle and key bytes must remain valid through the call. Callbacks must obey the header's
/// synchronous borrowing contract, must not unwind, and must not release this handle.
pub unsafe extern "C" fn native_property_cache_query(
    cache: *const c_void,
    key: *const u8,
    key_length: usize,
    bypass: u8,
    recompute: Recompute,
    recompute_context: *mut c_void,
    output: Emit,
    output_context: *mut c_void,
) -> i32 {
    unsafe extern "C" fn collect(
        context: *mut c_void,
        bytes: *const u8,
        length: usize,
        present: u8,
    ) -> i32 {
        let result = &mut *context.cast::<Option<Option<Arc<Vec<u8>>>>>();
        if result.is_some() {
            return -3;
        }
        *result = Some(if present == 0 {
            None
        } else {
            let value = if length == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(bytes, length).to_vec()
            };
            Some(Arc::new(value))
        });
        0
    }
    let key = if key_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(key, key_length)
    };
    let result = (*cache.cast::<Cache>()).query(key, bypass != 0, || {
        let mut result: Option<Option<Arc<Vec<u8>>>> = None;
        let status = recompute(
            recompute_context,
            collect,
            (&mut result as *mut Option<Option<Arc<Vec<u8>>>>).cast(),
        );
        if status != 0 {
            return Err(status);
        }
        result.ok_or(-3).map(|value| value.map(CachedValue::Bytes))
    });
    match result {
        Err(status) => status,
        Ok(None) => output(output_context, std::ptr::null(), 0, 0),
        Ok(Some(CachedValue::Bytes(value))) =>
            output(output_context, value.as_ptr(), value.len(), 1),
        // A byte callback never reads or copies a typed object's private layout.
        Ok(Some(CachedValue::Object(_))) => -3,
    }
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The cache name must be a valid terminated string for this call.
pub unsafe extern "C" fn native_property_cache_disable_local(name: *const c_char) {
    disable_cache_by_name(CStr::from_ptr(name));
}

#[cfg(native_framework_libcore)]
pub(crate) fn disable_local(name: &str) -> Result<(), std::ffi::NulError> {
    disable_cache_by_name(&CString::new(name)?);
    Ok(())
}

pub(crate) fn disable_cache_by_name(name: &CStr) {
    let mut global = lock(&GLOBAL);
    if global.disabled_names.contains(name) {
        return;
    }
    for cache in global.caches.iter().filter_map(Weak::upgrade) {
        if cache.name.as_c_str() == name {
            let mut state = lock(&cache.state);
            cache.disabled.store(true, Ordering::SeqCst);
            state.clear();
        }
    }
    global.disabled_names.insert(name.to_owned());
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The property name must be a valid terminated string for this call.
pub unsafe extern "C" fn native_property_cache_invalidate(property: *const c_char) -> WriteResult {
    WriteResult::from_result(invalidate(CStr::from_ptr(property)))
}
/// Invalidate the shared nonce unless this property is currently corked.
pub fn invalidate(property: &CStr) -> Result<(), PropertyWriteError> {
    let mut corks = lock(&CORKS);
    if corks.counts.get(property).copied().unwrap_or(0) > 0 {
        *corks.suppressed.entry(property.to_owned()).or_default() += 1;
        return Ok(());
    }
    invalidate_locked(property, &mut corks)
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The property name must be a valid terminated string for this call.
pub unsafe extern "C" fn native_property_cache_cork(property: *const c_char) -> i32 {
    cork_status(CStr::from_ptr(property)).err().unwrap_or(0)
}
pub(crate) fn cork_status(property: &CStr) -> Result<(), i32> {
    cork_original(property).map_err(|_| -1)
}
fn cork_original(property: &CStr) -> Result<(), PropertyWriteError> {
    let mut corks = lock(&CORKS);
    let count = corks.counts.get(property).copied().unwrap_or(0);
    if count == 0 {
        if !matches!(read_nonce(property), 0 | 1) {
            set_nonce(property, 2)?;
        }
    } else {
        let count = corks.suppressed.entry(property.to_owned()).or_default();
        *count = count.wrapping_add(1);
    }
    corks
        .counts
        .insert(property.to_owned(), count.wrapping_add(1));
    Ok(())
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
/// # Safety
/// The property name must be a valid terminated string for this call.
pub unsafe extern "C" fn native_property_cache_uncork(property: *const c_char) -> i32 {
    uncork_status(CStr::from_ptr(property)).err().unwrap_or(0)
}
pub(crate) fn uncork_status(property: &CStr) -> Result<(), i32> {
    uncork_original(property).map_err(Failure::legacy_code)
}
fn uncork_original(property: &CStr) -> Result<(), Failure> {
    let mut corks = lock(&CORKS);
    match corks.counts.get(property).copied().unwrap_or(0) {
        count if count < 1 => Err(Failure::Underflow(underflow_failure(property))),
        1 => {
            corks.counts.remove(property);
            invalidate_locked(property, &mut corks).map_err(Failure::Property)
        }
        count => {
            corks.counts.insert(property.to_owned(), count - 1);
            Ok(())
        }
    }
}

// The actual source of these errors, not integer transport codes or diagnostic text,
// determines the original Throwable object/category. The older C result remains limited.
pub(crate) enum Failure {
    Property(PropertyWriteError),
    Handler(native_handler_runtime::HandlerError),
    Underflow(native_handler_runtime::CallbackFailure),
}
impl Failure {
    pub(crate) fn legacy_code(self) -> i32 {
        match self { Self::Property(_) => -1, Self::Handler(_) => -4, Self::Underflow(_) => -2 }
    }
    pub(crate) fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        use native_handler_runtime::{CallbackFailure, HandlerError};
        match self {
            Self::Property(error) => property_write_failure(error),
            Self::Handler(HandlerError::CallbackFailed(error)) => error,
            Self::Handler(error) => CallbackFailure::new(error),
            Self::Underflow(error) => error,
        }
    }
}
/// Transfer the exact SystemProperties failure into the original platform callback path.
/// The producer's owned leaf and borrowed readout stay paired; no cause or stack is rebuilt.
pub fn property_write_failure(error: PropertyWriteError) -> native_handler_runtime::CallbackFailure {
    #[cfg(target_os="android")]
    { error.into_failure() }
    #[cfg(not(target_os="android"))]
    { let operations=*error.readout();let reference=error.into_wire().exception;leaf_failure(reference,operations) }
}

fn leaf_failure(reference: *mut c_void,
    operations: native_throwable_print_abi::LocalExceptionReadout)
    -> native_handler_runtime::CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException};
    // Frame/core-oj code is resident. Thread/Handler borrows this same producer leaf
    // throughout every describe/print and releases it once after callbacks return.
    unsafe { native_handler_runtime::CallbackFailure::from_uncaught(
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: reference,
                destroy: Some(leaf::native_throwable_leaf_release),
                describe: operations.describe },
            thread_death: operations.thread_death,
            print_stack: Some(leaf::native_throwable_leaf_print),
            readout: BorrowedException { context: reference, operations },
        }) }
}
fn underflow_failure(property: &CStr) -> native_handler_runtime::CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    // Property names accepted by the property service are ASCII. Construct the original
    // AssertionError at its underflow point, while sCorkLock is still held.
    let message = format!("cork underflow: {}", property.to_string_lossy());
    let description = native_throwable_text_abi::Description::utf8(
        "java.lang.AssertionError", Some(&message));
    let reference = unsafe {
        let capture = native_stack_trace_capture();
        leaf::native_throwable_leaf_create(description, capture)
    };
    leaf_failure(reference, LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: true,
    })
}
