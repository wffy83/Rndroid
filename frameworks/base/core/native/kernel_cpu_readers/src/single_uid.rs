// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete com.android.internal.os.KernelSingleUidTimeReader.java and original JNI.
//! The undeployed canReadBpfTimes native declaration has no implementation/caller in AOSP;
//! it and the purely VM method-registration metadata retire, without a readiness replacement.
use crate::native_kernel_cpu_readers::{gate::Gate, uid_bpf::Times};
use native_handler_runtime::CallbackFailure;
use crate::native_long_array_multi_state_counter::{LongArrayContainer, LongArrayMultiStateCounter};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
/// Same sorted SparseArray, retaining nullable test/source entries and mutable array aliases.
pub type UidCache = Arc<Mutex<Vec<(i32, Option<Times>)>>>;
/// Original cumulative proc-read error threshold.
pub const TOTAL_READ_ERROR_COUNT: i32 = 5;
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
fn times(values: Vec<i64>) -> Times {
    Arc::new(Mutex::new(values.into_boxed_slice()))
}
fn alloc(count: usize) -> Result<Vec<i64>, CallbackFailure> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(count, 0);
    Ok(values)
}
/// Concrete Injector overrides only. Calls remain synchronous on the caller, under the
/// reader's original reentrant exclusion for readDeltaMs; addDelta holds no reader lock.
pub trait Injector: Send + Sync {
    /// Read the original proc file through the shared Core Files.readAllBytes owner.
    fn read_data(&self, file: &str) -> Result<Vec<u8>, CallbackFailure> {
        crate::native_nio_file_owner::read_all_bytes(
            &file.encode_utf16().collect::<Vec<_>>(),
        )
    }
    /// Return the original millisecond BPF long[]; unavailable data returns an empty array.
    fn read_bpf_data(&self, uid: i32) -> Result<Times, CallbackFailure> {
        let values = read_bpf_sample_ms(uid)?.unwrap_or_default();
        Ok(times(
            values.into_iter().map(|value| value as i64).collect(),
        ))
    }
    /// Read one new BPF sample and update the supplied counter, without reader locking.
    fn add_delta(
        &self,
        uid: i32,
        counter: &LongArrayMultiStateCounter,
        timestamp_ms: i64,
        delta_out: Option<&mut LongArrayContainer>,
    ) -> Result<bool, CallbackFailure> {
        let sample = read_bpf_sample_ms(uid)?;
        add_delta_ms(counter, timestamp_ms, sample.as_deref(), delta_out)
    }
    /// Use the original per-cluster nanosecond test input in the same update path.
    fn add_delta_for_test(
        &self,
        _uid: i32,
        counter: &LongArrayMultiStateCounter,
        timestamp_ms: i64,
        nanos: Option<&[Vec<i64>]>,
        delta_out: Option<&mut LongArrayContainer>,
    ) -> Result<bool, CallbackFailure> {
        let sample = match nanos {
            None => None,
            Some(clusters) => {
                let size = clusters.iter().map(Vec::len).sum();
                let mut flattened = Vec::new();
                flattened
                    .try_reserve_exact(size)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for cluster in clusters {
                    for value in cluster {
                        flattened.push((*value as u64) / 1_000_000);
                    }
                }
                Some(flattened)
            }
        };
        add_delta_ms(counter, timestamp_ms, sample.as_deref(), delta_out)
    }
}
/// The original default Injector, with no extra cache or authority.
pub struct NativeInjector;
impl Injector for NativeInjector {}
/// data.last / member and external loan / same mutable SparseArray and per-UID long[] / removal,
/// setAll replacement or last alias. The first accepted sample is also the returned delta array.
/// injector / member / original injected or native source / reader end.
/// gate / member / original this-monitor transaction domain, including source reentry / reader end.
/// data / member / only original availability/read-count/verified fields / reader end.
/// Removed cache membership releases its own hold immediately rather than Java SparseArray's
/// eventual tombstone compaction; live getLastUidCpuTimeMs/array aliases keep their own storage.
pub struct KernelSingleUidTimeReader {
    count: i32,
    data: Mutex<Data>,
    injector: Arc<dyn Injector>,
    gate: Gate,
}
struct Data {
    last: UidCache,
    errors: i32,
    available: bool,
    bpf: bool,
    verified: bool,
}
impl KernelSingleUidTimeReader {
    /// Construct the reader with its original native Injector.
    pub fn new(count: i32) -> Self {
        Self::with_injector(count, Arc::new(NativeInjector))
    }
    /// Original testing constructor with the concrete synchronous source overrides.
    pub fn with_injector(count: i32, injector: Arc<dyn Injector>) -> Self {
        Self {
            count,
            injector,
            gate: Gate::default(),
            data: Mutex::new(Data {
                last: Arc::new(Mutex::new(Vec::new())),
                errors: 0,
                available: count != 0,
                bpf: true,
                verified: false,
            }),
        }
    }
    /// Return the original availability flag, without probing or resetting it.
    pub fn single_uid_cpu_times_available(&self) -> bool {
        lock(&self.data).available
    }
    /// Original testing setter; read counters and BPF/verification flags remain unchanged.
    pub fn set_single_uid_cpu_times_available(&self, available: bool) {
        lock(&self.data).available = available;
    }
    /// Return the same mutable SparseArray and its independently retained time arrays.
    pub fn get_last_uid_cpu_time_ms(&self) -> UidCache {
        lock(&self.data).last.clone()
    }
    /// Read BPF first, then proc fallback, retaining original catch and disable boundaries.
    pub fn read_delta_ms(&self, uid: i32) -> Result<Option<Times>, CallbackFailure> {
        let _scope = self.gate.write();
        if !lock(&self.data).available {
            return Ok(None);
        }
        let use_bpf = lock(&self.data).bpf;
        if use_bpf {
            let values = self.injector.read_bpf_data(uid)?;
            let size = lock(&values).len();
            if size == 0 {
                lock(&self.data).bpf = false;
            } else if !lock(&self.data).verified && size != self.count as usize {
                lock(&self.data).available = false;
                return Ok(None);
            } else {
                lock(&self.data).verified = true;
                return self.compute_delta(uid, values);
            }
        }
        let file = format!("/proc/uid/{uid}/time_in_state");
        let result = (|| {
            let bytes = self.injector.read_data(&file)?;
            if !lock(&self.data).verified {
                self.verify_cpu_freqs_count(bytes.len(), &file)?;
            }
            let count = usize::try_from(self.count).map_err(|_| {
                native_throwable_sdk::negative_array_size_message(Some(
                    &self.count.to_string().encode_utf16().collect::<Vec<_>>(),
                ))
            })?;
            let mut values = alloc(count)?;
            for (i, value) in values.iter_mut().enumerate() {
                let start = i * 8;
                let bytes = bytes
                    .get(start..start + 8)
                    .ok_or_else(native_throwable_sdk::buffer_underflow_failure)?;
                let mut word = [0; 8];
                word.copy_from_slice(bytes);
                *value = i64::from_ne_bytes(word).wrapping_mul(10);
            }
            Ok(times(values))
        })();
        match result {
            Ok(values) => self.compute_delta(uid, values),
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::Exception,
                ) =>
            {
                let mut data = lock(&self.data);
                data.errors = data.errors.wrapping_add(1);
                if data.errors >= TOTAL_READ_ERROR_COUNT {
                    data.available = false;
                }
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
    fn verify_cpu_freqs_count(&self, bytes: usize, file: &str) -> Result<(), CallbackFailure> {
        let count = bytes / 8;
        if self.count as usize != count {
            lock(&self.data).available = false;
            return Err(native_throwable_sdk::illegal_state_message(Some(&format!("Freq count didn't match,count from /proc/uid_time_in_state={}, butcount from {file}={count}", self.count).encode_utf16().collect::<Vec<_>>())));
        }
        lock(&self.data).verified = true;
        Ok(())
    }
    /// Return a positive delta and commit the same latest array only after validation.
    pub fn compute_delta(&self, uid: i32, latest: Times) -> Result<Option<Times>, CallbackFailure> {
        let _scope = self.gate.write();
        if !lock(&self.data).available {
            return Ok(None);
        }
        let cache = self.get_last_uid_cpu_time_ms();
        let previous = {
            let rows = lock(&cache);
            rows.binary_search_by_key(&uid, |row| row.0)
                .ok()
                .and_then(|i| rows[i].1.clone())
        };
        let Some(delta) = self.get_delta_locked(previous.as_ref(), &latest)? else {
            return Ok(None);
        };
        if !lock(&delta).iter().rev().any(|value| *value > 0) {
            return Ok(None);
        }
        let mut rows = lock(&cache);
        match rows.binary_search_by_key(&uid, |row| row.0) {
            Ok(i) => {
                rows[i].1 = Some(latest);
            }
            Err(i) => {
                rows.try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                rows.insert(i, (uid, Some(latest)));
            }
        }
        Ok(Some(delta))
    }
    /// Original protected delta helper: preserve first-sample alias, wrapping subtraction and validation order.
    pub fn get_delta_locked(
        &self,
        last: Option<&Times>,
        latest: &Times,
    ) -> Result<Option<Times>, CallbackFailure> {
        // No two mutable-array guards coexist: a prior sample can be the very same array.
        let latest_values = lock(latest);
        if latest_values.iter().rev().any(|value| *value < 0) {
            return Ok(None);
        }
        let Some(last) = last else {
            return Ok(Some(latest.clone()));
        };
        let mut delta = alloc(latest_values.len())?;
        delta.copy_from_slice(&latest_values);
        drop(latest_values);
        let last_values = lock(last);
        for i in (0..delta.len()).rev() {
            let previous = last_values.get(i).ok_or_else(|| {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={i}", last_values.len())
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?;
            delta[i] = delta[i].wrapping_sub(*previous);
            if delta[i] < 0 {
                return Ok(None);
            }
        }
        Ok(Some(times(delta)))
    }
    /// Clear the same cache, then clone non-null input arrays in reverse key order.
    pub fn set_all_uids_cpu_times_ms(&self, values: &UidCache) -> Result<(), CallbackFailure> {
        let _scope = self.gate.write();
        let cache = self.get_last_uid_cpu_time_ms();
        lock(&cache).clear();
        // Passing the same SparseArray first clears it, exactly as the Java body does.
        let size = lock(values).len();
        for index in (0..size).rev() {
            let (uid, source) = {
                let source = lock(values);
                source[index].clone()
            };
            let Some(source) = source else {
                continue;
            };
            let original = lock(&source);
            let mut copy = alloc(original.len())?;
            copy.copy_from_slice(&original);
            drop(original);
            let mut rows = lock(&cache);
            let index = rows
                .binary_search_by_key(&uid, |row| row.0)
                .unwrap_or_else(|i| i);
            rows.try_reserve(1)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            rows.insert(index, (uid, Some(times(copy))));
        }
        Ok(())
    }
    /// Remove this reader's cache membership only; do not remove any kernel UID data.
    pub fn remove_uid(&self, uid: i32) {
        let _scope = self.gate.write();
        let cache = self.get_last_uid_cpu_time_ms();
        let mut rows = lock(&cache);
        if let Ok(index) = rows.binary_search_by_key(&uid, |row| row.0) {
            rows.remove(index);
        }
    }
    /// Insert the original nullable boundaries, then remove the inclusive signed UID range.
    pub fn remove_uids_in_range(&self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        if end < start {
            return Ok(());
        }
        let _scope = self.gate.write();
        let cache = self.get_last_uid_cpu_time_ms();
        let mut rows = lock(&cache);
        for boundary in [start, end] {
            match rows.binary_search_by_key(&boundary, |row| row.0) {
                Ok(index) => rows[index].1 = None,
                Err(index) => {
                    rows.try_reserve(1)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    rows.insert(index, (boundary, None));
                }
            }
        }
        // Both original put operations have succeeded; neither lookup can now fail.
        let first = rows.partition_point(|row| row.0 < start);
        let end = rows.partition_point(|row| row.0 <= end);
        rows.drain(first..end);
        Ok(())
    }
    /// Read one new BPF sample and update the supplied counter, without reader locking.
    pub fn add_delta(
        &self,
        uid: i32,
        counter: &LongArrayMultiStateCounter,
        timestamp_ms: i64,
        delta: Option<&mut LongArrayContainer>,
    ) -> Result<(), CallbackFailure> {
        self.injector
            .add_delta(uid, counter, timestamp_ms, delta)
            .map(|_| ())
    }
}
/// JNI's concrete eBPF sample facet, shared by the actual BatteryStats consumer. None is an
/// unavailable sample; Some(empty) remains an available zero-width sample for addDelta.
pub fn read_bpf_sample_ms(uid: i32) -> Result<Option<Vec<u64>>, CallbackFailure> {
    struct Output {
        values: Vec<u64>,
        failed: bool,
    }
    // ABI-INTEROP: getUidCpuFreqTimeMs
    unsafe extern "C" fn receive(context: *mut c_void, data: *const u64, count: usize) -> bool {
        let output = &mut *context.cast::<Output>();
        if output.values.try_reserve_exact(count).is_err() {
            output.failed = true;
            return false;
        }
        if count != 0 {
            output
                .values
                .extend_from_slice(std::slice::from_raw_parts(data, count));
        }
        true
    }
    let mut output = Output {
        values: Vec::new(),
        failed: false,
    };
    let available =
        unsafe { native_single_uid_times_ms(uid, (&mut output as *mut Output).cast(), receive) };
    if output.failed {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    Ok(available.then_some(output.values))
}
/// Original JNI addCpuTimeInFreqDelta after flattening/conversion; a missing or wrong-size
/// sample leaves both the counter and optional delta container untouched.
pub fn add_delta_ms(
    counter: &LongArrayMultiStateCounter,
    timestamp_ms: i64,
    values: Option<&[u64]>,
    delta_out: Option<&mut LongArrayContainer>,
) -> Result<bool, CallbackFailure> {
    let Some(values) = values else {
        return Ok(false);
    };
    if values.len() != counter.get_array_length() {
        // Retain the original JNI ALOGE main buffer, null tag and signed int formatting.
        unsafe { native_single_uid_times_mismatch(values.len(), counter.get_array_length()) };
        return Ok(false);
    }
    match delta_out {
        None => counter.update_slice(values, timestamp_ms)?,
        Some(container) => counter.update_delta_container(values, timestamp_ms, container)?,
    }
    Ok(true)
}
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_single_uid_times_mismatch,
    native_single_uid_times_ms,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_single_uid_times_mismatch(actual: usize, expected: usize);
    fn native_single_uid_times_ms(
        uid: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u64, usize) -> bool,
    ) -> bool;
}
