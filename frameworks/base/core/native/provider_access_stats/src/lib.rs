// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ProviderAccessStats.java
//   Copyright (C) 2018 The Android Open Source Project

//! core/java/com/android/internal/util/ProviderAccessStats.java, owned by Framework.
//! All eight counters, per-thread outermost timing and live dump follow Android 14.
//! A private recursive exclusion domain preserves actual PrintWriter callback reentry;
//! no data loan spans output, and each UID/counter read stays at its original position.
//! No same-name test exists in coretests, utiltests or CTS. No thread/IPC/identity change.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_core_oj::{native_formatter_string_argument::{format_default_values, Value},
    native_print_writer::PrintWriterReceiver};
use parking_lot::ReentrantMutex;
use std::{cell::Cell, collections::TryReserveError, ffi::c_void, sync::{Arc, Mutex}};

/// - 0 / member / sorted UID and signed-long counter storage / containing stats instance drop.
#[derive(Default)]
struct SparseLongs(Vec<(i32, i64)>);
impl SparseLongs {
    fn new(capacity: usize) -> Result<Self, TryReserveError> {
        let mut values = Vec::new(); values.try_reserve_exact(capacity)?; Ok(Self(values))
    }
    fn get(&self, uid: i32) -> i64 {
        self.0.binary_search_by_key(&uid, |entry| entry.0).map_or(0, |index| self.0[index].1)
    }
    fn put(&mut self, uid: i32, value: i64) -> Result<(), TryReserveError> {
        match self.0.binary_search_by_key(&uid, |entry| entry.0) {
            Ok(index) => self.0[index].1 = value,
            Err(index) => {
                self.0.try_reserve(1)?;
                self.0.insert(index, (uid, value));
            }
        }
        Ok(())
    }
}
/// - all_uids / member / sorted union of UIDs with any increment / stats instance drop.
/// - counters / member / eight independent per-UID counters / stats instance drop.
/// - durations / member / outermost-operation milliseconds by finishing UID / stats instance drop.
struct Fields {
    // Original AllCallingUids SparseBooleanArray (values are only true).
    all_uids: SparseLongs,
    // Original Query, Batch, Insert, Update, Delete, and the three in-batch arrays.
    counters: [SparseLongs; 8],
    durations: SparseLongs,
}
#[derive(Clone, Copy, Default)]
struct PerThreadData { nests: i32, started: i64 }
// Each original mThreadLocal has one Native pthread key, without a Java key,
// weak-key map, thread attachment or generic TLS protocol. Only the two scalar
// business fields live in its per-thread allocation. No provider is retained.
// Bionic bits/pthread_types.h defines pthread_key_t as int on both product ABIs.
extern "C" {
    fn pthread_key_create(key: *mut i32, destructor: Option<unsafe extern "C" fn(*mut c_void)>) -> i32;
    fn pthread_getspecific(key: i32) -> *mut c_void;
    fn pthread_setspecific(key: i32, value: *const c_void) -> i32;
    fn pthread_key_delete(key: i32) -> i32;
}
struct ThreadKey(i32);
impl ThreadKey {
    fn new() -> Result<Arc<Self>, CallbackFailure> {
        let mut key = 0;
        let result = unsafe { pthread_key_create(&mut key, Some(retire_thread_data)) };
        if result != 0 { return Err(native_throwable_sdk::out_of_memory_failure()); }
        Ok(Arc::new(Self(key)))
    }
    fn data(self: &Arc<Self>) -> Result<&Cell<PerThreadData>, CallbackFailure> {
        let mut pointer = unsafe { pthread_getspecific(self.0) }.cast::<ThreadData>();
        if pointer.is_null() {
            let data = Box::new(ThreadData { key: self.clone(), data: Cell::new(PerThreadData::default()) });
            if unsafe { pthread_setspecific(self.0, (&*data as *const ThreadData).cast()) } != 0 {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
            pointer = Box::into_raw(data);
        }
        // This OS thread alone accesses its value. self keeps the key allocated;
        // no callback or thread-exit operation occurs in these primitive loans.
        Ok(unsafe { &(*pointer).data })
    }
}
impl Drop for ThreadKey {
    fn drop(&mut self) { unsafe { pthread_key_delete(self.0); } }
}
/// - key / member / keep the pthread key valid through this thread's destructor / OS thread exit.
struct ThreadData { key: Arc<ThreadKey>, data: Cell<PerThreadData> }
// ABI-INTEROP: pthread_key_create
unsafe extern "C" fn retire_thread_data(value: *mut c_void) {
    let data = Box::from_raw(value.cast::<ThreadData>());
    // pthread cleared its slot before invoking this destructor. Retire both
    // scalars and the key capability; no business owner/callback can run here.
    drop(data.key);
}
/// The same Framework allocation retained by each provider's final mStats field.
/// - lock / member / original mLock including synchronous output reentry / instance drop.
/// - fields / member / all original primitive arrays under one short data lock / instance drop.
/// - thread_key / member / per-instance, OS-thread-isolated nesting and start time / last TLS slot.
/// Local lifetime boundary: Java weak ThreadLocal entries can await a later map
/// cleanup. Native scalar slots and their small key resource end at OS thread
/// exit; they never retain the provider or its statistics. An unused key ends
/// immediately with the provider. No finalizer or background cleanup is added.
/// Actual consumers are final fields of CalendarProvider2, AbstractContactsProvider
/// and CallLogProvider, retained for their provider process lifetime. This narrow
/// Native TLS choice is not a general-purpose dynamic ThreadLocal implementation.
pub struct ProviderAccessStats {
    lock: ReentrantMutex<()>,
    start_uptime: i64,
    fields: Mutex<Fields>,
    thread_key: Arc<ThreadKey>,
}
impl ProviderAccessStats {
    /// Original construction order, including the start uptime and selected initial capacities.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let lock = ReentrantMutex::new(());
        let started = native_system_clock_client::uptime_millis();
        let all_uids = SparseLongs::new(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let queries = SparseLongs::new(16).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let durations = SparseLongs::new(16).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let thread_key = ThreadKey::new()?;
        Ok(Arc::new(Self { lock, start_uptime: started, thread_key, fields: Mutex::new(Fields {
            all_uids, counters: [queries, SparseLongs::default(), SparseLongs::default(),
                SparseLongs::default(), SparseLongs::default(), SparseLongs::default(),
                SparseLongs::default(), SparseLongs::default()], durations,
        }) }))
    }
    fn increment(self: &Arc<Self>, uid: i32, counter: usize) -> Result<(), CallbackFailure> {
        {
            let _exclusive = self.lock.lock();
            let result = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let next = fields.counters[counter].get(uid).wrapping_add(1);
                fields.counters[counter].put(uid, next).and_then(|()| fields.all_uids.put(uid, 1))
            };
            result.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        let slot = self.thread_key.data()?;
        let mut data = slot.get();
        data.nests = data.nests.wrapping_add(1);
        slot.set(data);
        if data.nests == 1 {
            data.started = native_system_clock_client::uptime_millis();
            slot.set(data);
        }
        Ok(())
    }
    /// Original incrementQueryStats, before Calendar clears Binder identity.
    pub fn increment_query(self: &Arc<Self>, uid: i32) -> Result<(), CallbackFailure> { self.increment(uid, 0) }
    /// Original update counter chooses the actual applyingBatch value, not an inferred default.
    pub fn increment_update(self: &Arc<Self>, uid: i32, in_batch: bool) -> Result<(), CallbackFailure> {
        self.increment(uid, if in_batch { 6 } else { 3 })
    }
    /// Original incrementInsertStats, including the in-batch counter.
    pub fn increment_insert(self: &Arc<Self>, uid: i32, in_batch: bool) -> Result<(), CallbackFailure> {
        self.increment(uid, if in_batch { 5 } else { 2 })
    }
    /// Original incrementDeleteStats and actual inBatch selection.
    pub fn increment_delete(self: &Arc<Self>, uid: i32, in_batch: bool) -> Result<(), CallbackFailure> {
        self.increment(uid, if in_batch { 7 } else { 4 })
    }
    /// Original incrementBatchStats; nested operations share the outermost start.
    pub fn increment_batch(self: &Arc<Self>, uid: i32) -> Result<(), CallbackFailure> { self.increment(uid, 1) }
    /// Original finishOperation's same-thread nesting decrement and minimum-one timing.
    pub fn finish(self: &Arc<Self>, uid: i32) -> Result<(), CallbackFailure> {
        let slot = self.thread_key.data()?;
        let mut data = slot.get();
        data.nests = data.nests.wrapping_sub(1);
        slot.set(data);
        let started = (data.nests == 0).then_some(data.started);
        if let Some(started) = started {
            let duration = native_system_clock_client::uptime_millis().wrapping_sub(started).max(1);
            let _exclusive = self.lock.lock();
            let result = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let next = fields.durations.get(uid).wrapping_add(duration);
                fields.durations.put(uid, next)
            };
            result.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        Ok(())
    }
    /// Original dump(PrintWriter,String), preserving virtual overloads, nullable
    /// prefix, sorted live UIDs, default FORMAT locale and all error prefixes.
    /// Output is synchronously borrowed, never retained by this statistics object.
    pub fn dump(&self, writer: Option<&dyn PrintWriterReceiver>, prefix: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        let _exclusive = self.lock.lock();
        let writer = writer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        writer.print_string(Some(&ascii(b"  Process uptime: ")))?;
        writer.print_long(native_system_clock_client::uptime_millis()
            .wrapping_sub(self.start_uptime) / (60 * 1000))?;
        writer.println_string(Some(&ascii(b" minutes")))?;
        writer.println_empty()?;
        writer.print_string(prefix)?;
        writer.println_string(Some(&ascii(b"Client activities:")))?;
        writer.print_string(prefix)?;
        writer.println_string(Some(&ascii(b"  UID        Query  Insert Update Delete   Batch Insert Update Delete          Sec")))?;
        let mut index = 0;
        loop {
            let uid = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.all_uids.0.get(index).map(|entry| entry.0)
            };
            let Some(uid) = uid else { break; };
            writer.print_string(prefix)?;
            let (counts, duration) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.counters.each_ref().map(|array| array.get(uid)), fields.durations.get(uid))
            };
            let text = format_default_values(&ascii(b"  %-9d %6d  %6d %6d %6d  %6d %6d %6d %6d %12.3f"), &[
                Value::Integer(Some(uid)), Value::Long(Some(counts[0])),
                Value::Long(Some(counts[2])), Value::Long(Some(counts[3])),
                Value::Long(Some(counts[4])), Value::Long(Some(counts[1])),
                Value::Long(Some(counts[5])), Value::Long(Some(counts[6])),
                Value::Long(Some(counts[7])), Value::Double(Some(duration as f64 / 1000.0)),
            ])?;
            writer.println_string(Some(&text))?;
            index += 1;
        }
        writer.println_empty()?;
        Ok(())
    }

}
const fn ascii<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut output = [0; N];
    let mut i = 0;
    while i < N { output[i] = text[i] as u16; i += 1; }
    output
}

fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: C:com.android.internal.util.ProviderAccessStats#<init>()
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<ProviderAccessStats>()); }
// API: C:com.android.internal.util.ProviderAccessStats#<init>()
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<ProviderAccessStats>())); }
unsafe fn borrowed(value: *const Reference) -> Arc<ProviderAccessStats> {
    let value = (*value).as_ptr().cast::<ProviderAccessStats>();
    Arc::increment_strong_count(value); Arc::from_raw(value)
}
/// Original constructor, returning one same-owner reference, not a metrics snapshot.
/// # Safety
/// output is exclusive writable Reference storage and remains untouched on failure.
// API: C:com.android.internal.util.ProviderAccessStats#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_provider_access_stats_sdk_new(output: *mut SharedReference) -> *mut c_void {
    match ProviderAccessStats::new() {
        Ok(value) => { output.write(SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(value).cast(), retain, release))); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// Original incrementQueryStats, called on this same live instance.
/// # Safety
/// value is a live original ProviderAccessStats SDK reference.
// API: M:com.android.internal.util.ProviderAccessStats#incrementQueryStats(int)
#[no_mangle]
pub unsafe extern "C" fn native_provider_access_stats_sdk_query(value: *const Reference, uid: i32) -> *mut c_void {
    result(borrowed(value).increment_query(uid))
}
/// Original incrementUpdateStats with the caller's original applyingBatch field.
/// # Safety
/// value is the same live original object as its constructor-issued reference.
// API: M:com.android.internal.util.ProviderAccessStats#incrementUpdateStats(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_provider_access_stats_sdk_update(value: *const Reference, uid: i32,
    in_batch: bool) -> *mut c_void { result(borrowed(value).increment_update(uid, in_batch)) }
/// # Safety
/// value is the same constructor-issued live statistics object.
// API: M:com.android.internal.util.ProviderAccessStats#incrementInsertStats(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_provider_access_stats_sdk_insert(value: *const Reference, uid: i32,
    in_batch: bool) -> *mut c_void { result(borrowed(value).increment_insert(uid, in_batch)) }
/// Original finishOperation; no lock/identity/ThreadLocal state is maintained by the APP SDK.
/// # Safety
/// value is live and the original same-thread caller balances its operation nesting.
// API: M:com.android.internal.util.ProviderAccessStats#finishOperation(int)
#[no_mangle]
pub unsafe extern "C" fn native_provider_access_stats_sdk_finish(value: *const Reference, uid: i32) -> *mut c_void {
    result(borrowed(value).finish(uid))
}
