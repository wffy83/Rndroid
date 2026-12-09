// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuUidBpfMapReader.java
//   Copyright (C) 2020 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_KernelCpuUidBpfMapReader.cpp
//   Copyright (C) 2020 The Android Open Source Project

//! KernelCpuUidBpfMapReader.java and its three original native readers.
use super::gate::{Gate, Read};
use native_handler_runtime::CallbackFailure;
use crate::native_internal_os_primitives::kernel_cpu_bpf_tracking;
use std::{ffi::c_void, sync::{Arc, Mutex, OnceLock, atomic::{AtomicUsize, Ordering}}};
/// Same mutable fixed long[]; legal aliases mutate elements without replacing its backing.
pub type Times = Arc<Mutex<Box<[i64]>>>;
/// Sorted signed UID keys, with each actual fixed Java long[] retained independently.
/// This is the original SparseArray's observable order; tombstones have no external surface.
pub type UidData = Vec<(i32, Times)>;
/// Same mutable UID cache, independently retained by a protected source or reader.
pub type Cache = Arc<Mutex<UidData>>;
#[derive(Clone, Copy)]
/// The three original BPF readers, with independent caches and native update cursors.
pub enum Kind {
    /// Flat frequency times, in cluster-first order.
    Frequency,
    /// Concurrent active time buckets.
    Active,
    /// Concurrent time buckets for each policy.
    Cluster,
}
/// Original protected read/start/dimensions overrides, kept only as the narrow actual source
/// capability. The AOSP test subclass uses this seam; product readers call the paired C++ owner.
/// Implementations run under the reader's write scope and must not recursively open that reader.
pub trait BpfSource: Send + Sync {
    /// Original startTrackingBpfTimes override, invoked before cache inspection.
    fn start_tracking(&self) -> bool;
    /// Original protected readBpfData override, committing its existing array prefix.
    fn read(&self, data: &mut Cache) -> Result<bool, CallbackFailure>;
    /// Original nullable dimension read; no source-level metadata cache is added.
    fn dimensions(&self) -> Result<Option<Times>, CallbackFailure>;
}
struct NativeSource(Kind);
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_kernel_cpu_uid_bpf_read,
    native_kernel_cpu_uid_bpf_dimensions,
    native_kernel_cpu_uid_bpf_remove,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_kernel_cpu_uid_bpf_read(kind: u32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, usize, usize, *const i64, usize, bool) -> bool) -> bool;
    fn native_kernel_cpu_uid_bpf_dimensions(kind: u32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool) -> bool;
    fn native_kernel_cpu_uid_bpf_remove(start: i32, end: i32) -> bool;
}
/// data / external loan / original cache during synchronous native call / call return.
/// current_array / member / original per-UID JNI local array, including failed put / next UID.
/// failure / member / first original thrown completion / returned to the same caller.
struct NativeRead<'a> { data: &'a mut UidData, current_array: Option<Times>, failure: Option<CallbackFailure> }
impl NativeRead<'_> {
    fn fail(&mut self, failure: CallbackFailure) { if self.failure.is_none() { self.failure = Some(failure); } }
}
// ABI-INTEROP: getUidsUpdatedCpuFreqTimes, getUidsUpdatedConcurrentTimes
unsafe extern "C" fn receive(raw: *mut c_void, uid: i32, size: usize, offset: usize,
    values: *const i64, count: usize, new_row: bool) -> bool {
    let read = &mut *raw.cast::<NativeRead<'_>>();
    if new_row {
        match read.data.binary_search_by_key(&uid, |row| row.0) {
            Ok(index) => read.current_array = Some(read.data[index].1.clone()),
            Err(index) => {
                // NewLongArray null is the original explicit native early-return boundary.
                // SparseArray.put can throw later while getUidArray still returns that array;
                // it therefore retains the first failure but does not stop subsequent copy/UIDs.
                let mut array = Vec::new();
                if array.try_reserve_exact(size).is_err() {
                    read.fail(native_throwable_sdk::out_of_memory_failure()); return false;
                }
                array.resize(size, 0);
                let array = Arc::new(Mutex::new(array.into_boxed_slice()));
                read.current_array = Some(array.clone());
                if read.data.try_reserve(1).is_err() { read.fail(native_throwable_sdk::out_of_memory_failure()); }
                else { read.data.insert(index, (uid, array)); }
            }
        }
    }
    let target = read.current_array.as_ref().expect("C++ starts each row before copying its regions").clone();
    let mut array = target.lock().unwrap_or_else(|e| e.into_inner());
    if offset > array.len() || count > array.len() - offset {
        drop(array);
        read.fail(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &"Array region out of bounds".encode_utf16().collect::<Vec<_>>())));
        // Original SetLongArrayRegion throws without making its C++ caller return. Later
        // regions/UIDs and the static lastUpdate commit still run, with the first error owned.
        return true;
    }
    if count != 0 { array[offset..offset + count].copy_from_slice(std::slice::from_raw_parts(values, count)); }
    true
}

impl BpfSource for NativeSource {
    fn start_tracking(&self) -> bool { kernel_cpu_bpf_tracking::start_tracking() }
    fn read(&self, data: &mut Cache) -> Result<bool, CallbackFailure> {
        let mut values = data.lock().unwrap_or_else(|e| e.into_inner());
        let mut read = NativeRead { data: &mut values, current_array: None, failure: None };
        let success = unsafe { native_kernel_cpu_uid_bpf_read(self.0 as u32,
            (&mut read as *mut NativeRead<'_>).cast(), receive) };
        if let Some(error) = read.failure { Err(error) } else { Ok(success) }
    }
    fn dimensions(&self) -> Result<Option<Times>, CallbackFailure> {
        if matches!(self.0, Kind::Frequency) { return kernel_cpu_bpf_tracking::get_freqs_internal(); }
        struct Dimensions { value: Option<Times>, failure: Option<CallbackFailure> }
        // ABI-INTEROP: get_nprocs_conf, getUidConcurrentTimes
        unsafe extern "C" fn take(context: *mut c_void, data: *const i64, length: usize) -> bool {
            let output = &mut *context.cast::<Dimensions>();
            let mut array = Vec::new();
            if array.try_reserve_exact(length).is_err() { output.failure = Some(native_throwable_sdk::out_of_memory_failure()); return false; }
            if length != 0 { array.extend_from_slice(std::slice::from_raw_parts(data, length)); }
            output.value = Some(Arc::new(Mutex::new(array.into_boxed_slice()))); true
        }
        let mut output = Dimensions { value: None, failure: None };
        unsafe { native_kernel_cpu_uid_bpf_dimensions(self.0 as u32,
            (&mut output as *mut Dimensions).cast(), take) };
        if let Some(error) = output.failure { Err(error) } else { Ok(output.value) }
    }
}
struct Data { values: Cache, last_read: i64 }
/// source / member / original subclass's start/read/dimensions behavior / reader end.
/// data.values / member / original shared cache and fixed time arrays / removal or last holder.
/// gate / member / original read/write exclusion / reader end; data mutex is a short borrow.
/// Frequency remove flattens the nested Java write lock while preserving its entire outer
/// scope and unconditional native removal (even when base validation/error limit returns).
/// Iterators borrow the owner and stay on the opening thread. Local lifetime difference:
/// omitted close and thrown read/source failures release by Native scope exit, rather than
/// permanently leaking a Java lock. Existing committed cache arrays remain visible. Removed
/// rows release their cache ownership at removal, rather than a later SparseArray compaction;
/// protected-source aliases and independent fixed-array holders retain their actual storage.
pub struct KernelCpuUidBpfMapReader {
    kind: Option<Kind>, source: Arc<dyn BpfSource>, gate: Gate, data: Mutex<Data>, errors: AtomicUsize,
}
impl KernelCpuUidBpfMapReader {
    /// Construct one of the original concrete native readers.
    pub fn new(kind: Kind) -> Self { Self::from_source(Some(kind), Arc::new(NativeSource(kind))) }
    /// Construct the original protected-source fixture with shared mutable cache ownership.
    pub fn from_source(kind: Option<Kind>, source: Arc<dyn BpfSource>) -> Self {
        Self { kind, source, gate: Gate::default(), data: Mutex::new(Data { values: Arc::new(Mutex::new(Vec::new())), last_read: 0 }), errors: AtomicUsize::new(0) }
    }
    fn tag(&self) -> &'static str { match self.kind {
        Some(Kind::Frequency) => "KernelCpuUidFreqTimeBpfMapReader",
        Some(Kind::Active) => "KernelCpuUidActiveTimeBpfMapReader",
        Some(Kind::Cluster) => "KernelCpuUidClusterTimeBpfMapReader",
        None => "KernelCpuUidTestBpfMapReader",
    } }
    /// Start tracking through this reader's actual source.
    pub fn start_tracking_bpf_times(&self) -> bool { self.source.start_tracking() }
    /// Return original metadata without implicitly starting tracking.
    pub fn get_data_dimensions(&self) -> Result<Option<Times>, CallbackFailure> { self.source.dimensions() }
    fn valid(&self) -> bool {
        let data = self.data.lock().unwrap_or_else(|e| e.into_inner());
        !data.values.lock().unwrap_or_else(|e| e.into_inner()).is_empty() && (native_handler_runtime::elapsed_realtime_millis() as i64).wrapping_sub(data.last_read) < 500
    }
    /// Open a locked cache iterator, with the original six-failure rejection boundary.
    pub fn open(&self, ignore_cache: bool) -> Result<Option<BpfMapIterator<'_>>, CallbackFailure> {
        if self.errors.load(Ordering::Relaxed) > 5 { return Ok(None); }
        if !self.start_tracking_bpf_times() {
            super::record(self.tag(), true, "Failed to start tracking")?;
            self.errors.fetch_add(1, Ordering::Relaxed); return Ok(None);
        }
        if !ignore_cache {
            let read = self.gate.read();
            if self.valid() { return Ok(Some(BpfMapIterator { reader: self, lease: read, position: 0 })); }
            drop(read);
        }
        let write = self.gate.write();
        if !ignore_cache && self.valid() { return Ok(Some(BpfMapIterator { reader: self, lease: write.downgrade(), position: 0 })); }
        // Move cache out of the short borrow before invoking the original protected method.
        // The write scope still excludes every iterator and concurrent refresh/removal.
        let mut values = self.data.lock().unwrap_or_else(|e| e.into_inner()).values.clone();
        let result = self.source.read(&mut values);
        self.data.lock().unwrap_or_else(|e| e.into_inner()).values = values;
        if result? {
            self.data.lock().unwrap_or_else(|e| e.into_inner()).last_read = native_handler_runtime::elapsed_realtime_millis() as i64;
            return Ok(Some(BpfMapIterator { reader: self, lease: write.downgrade(), position: 0 }));
        }
        drop(write);
        self.errors.fetch_add(1, Ordering::Relaxed);
        super::record(self.tag(), true, "Failed to read bpf times")?;
        Ok(None)
    }
    /// Remove inclusive cache keys and, for frequency readers, original native UID times.
    pub fn remove_uids_in_range(&self, start: i32, end: i32) {
        let frequency = matches!(self.kind, Some(Kind::Frequency));
        if !frequency && (self.errors.load(Ordering::Relaxed) > 5 || start < 0 || end < start) { return; }
        let _write = self.gate.write();
        if !frequency || (self.errors.load(Ordering::Relaxed) <= 5 && start >= 0 && end >= start) {
            let data = self.data.lock().unwrap_or_else(|e| e.into_inner());
            data.values.lock().unwrap_or_else(|e| e.into_inner()).retain(|(uid, _)| *uid < start || *uid > end);
        }
        if frequency { unsafe { native_kernel_cpu_uid_bpf_remove(start, end) }; }
    }
}
/// reader / external loan / same owner/cache / close or same-thread scope exit.
/// lease / external loan / read lock held across the entire iteration / same boundary.
pub struct BpfMapIterator<'a> { reader: &'a KernelCpuUidBpfMapReader, lease: Read<'a>, position: usize }
impl BpfMapIterator<'_> {
    /// Copy one signed UID and its current fixed array, preserving bounds failure prefixes.
    pub fn get_next_uid(&mut self, buffer: &mut [i64]) -> Result<bool, CallbackFailure> {
        let data = self.reader.data.lock().unwrap_or_else(|e| e.into_inner());
        let values = data.values.clone(); drop(data);
        let values = values.lock().unwrap_or_else(|e| e.into_inner());
        let Some((uid, times)) = values.get(self.position) else { return Ok(false); };
        if buffer.is_empty() { return Err(native_throwable_sdk::array_index_out_of_bounds(0)); }
        buffer[0] = i64::from(*uid);
        let times = times.lock().unwrap_or_else(|e| e.into_inner());
        if times.len() > buffer.len() - 1 { return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &"arraycopy: destination too short".encode_utf16().collect::<Vec<_>>()))); }
        buffer[1..1 + times.len()].copy_from_slice(&times); self.position += 1; Ok(true)
    }
    /// Release the original read lease on the opening thread.
    pub fn close(self) { drop(self.lease); }
}
macro_rules! singleton {
    ($name:ident, $kind:ident) => {
        /// The original process-shared singleton, owned only by Framework.
        pub fn $name() -> &'static KernelCpuUidBpfMapReader {
        static READER: OnceLock<KernelCpuUidBpfMapReader> = OnceLock::new();
        READER.get_or_init(|| KernelCpuUidBpfMapReader::new(Kind::$kind))
    } };
}
singleton!(freq_time_reader, Frequency);
singleton!(active_time_reader, Active);
singleton!(cluster_time_reader, Cluster);
