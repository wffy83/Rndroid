// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuBpfTracking.java
//   Copyright (C) 2021 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_KernelCpuBpfTracking.cpp
//   Copyright (C) 2021 The Android Open Source Project

//! Complete com.android.internal.os.KernelCpuBpfTracking.java and paired original JNI.
//! Holding table: frequencies / member cached fixed array / original frequency map / process end;
//! clusters / member cached fixed array / mutable cluster-index map / process end. Escaped arrays
//! retain the same storage. Failed native reads return fresh empty arrays and are not cached.
//! Native library state and synchronization remain in the original libtimeinstate owner.
//! The original private empty constructor has no state or public construction surface.
//! Cache data locks only protect references: native reads, allocation and retired-array drops
//! happen outside them. Concurrent successful reads can replace the cache, as in the original
//! unsynchronized check/call/store; an already escaped array keeps its own original storage.
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
/// Original mutable Java long[] identity, exposed through a Native storage carrier.
///
/// Local development constraint: legal handle operations only borrow/read/write elements of
/// the same backing array. Do not replace the Box or change its length; unlike Java long[],
/// this Rust carrier does not enforce that restriction in its type. Current consumers perform
/// only element access and identity comparison, with no backing replacement.
pub type Frequencies = Arc<Mutex<Box<[i64]>>>;
/// Original mutable Java int[] identity, with the same no-backing-replacement constraint
/// as Frequencies. Element mutations remain visible through every alias of this array.
pub type Clusters = Arc<Mutex<Box<[i32]>>>;
static TRACKING: AtomicBool = AtomicBool::new(false);
static FREQUENCIES: Mutex<Option<Frequencies>> = Mutex::new(None);
static CLUSTERS: Mutex<Option<Clusters>> = Mutex::new(None);
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_kernel_cpu_bpf_supported,
    native_kernel_cpu_bpf_start,
    native_kernel_cpu_bpf_freqs,
    native_kernel_cpu_bpf_clusters,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_kernel_cpu_bpf_supported() -> bool;
    fn native_kernel_cpu_bpf_start() -> bool;
    fn native_kernel_cpu_bpf_freqs(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool,
    ) -> bool;
    fn native_kernel_cpu_bpf_clusters(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool,
    ) -> bool;
}
/// Original native isSupported, with no implicit tracking start.
pub fn is_supported() -> bool {
    unsafe { native_kernel_cpu_bpf_supported() }
}
/// Original separate check/call/store; a failed start is retried, with no added compare-exchange.
pub fn start_tracking() -> bool {
    if !TRACKING.load(Ordering::SeqCst) {
        TRACKING.store(unsafe { native_kernel_cpu_bpf_start() }, Ordering::SeqCst);
    }
    TRACKING.load(Ordering::SeqCst)
}
/// Holding table: value / member fixed array / synchronous native result / moved to the
/// caller or final read drop; failure / member original CF / callback allocation failure /
/// moved to the caller or final read drop.
pub(super) struct Read<T> {
    pub value: Option<Box<[T]>>,
    pub failure: Option<CallbackFailure>,
}
pub(super) unsafe fn copy_values<T: Copy>(
    data: *const T,
    length: usize,
) -> Result<Box<[T]>, CallbackFailure> {
    if length > i32::MAX as usize {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if length != 0 {
        values.extend_from_slice(std::slice::from_raw_parts(data, length));
    }
    Ok(values.into_boxed_slice())
}
// ABI-INTEROP: getCpuFreqs
pub(super) unsafe extern "C" fn receive_longs(
    context: *mut c_void,
    data: *const i64,
    length: usize,
) -> bool {
    let read = &mut *context.cast::<Read<i64>>();
    match copy_values(data, length) {
        Ok(value) => {
            read.value = Some(value);
            true
        }
        Err(e) => {
            read.failure = Some(e);
            false
        }
    }
}
// ABI-INTEROP: getCpuFreqs
unsafe extern "C" fn receive_ints(context: *mut c_void, data: *const i32, length: usize) -> bool {
    let read = &mut *context.cast::<Read<i32>>();
    match copy_values(data, length) {
        Ok(value) => {
            read.value = Some(value);
            true
        }
        Err(e) => {
            read.failure = Some(e);
            false
        }
    }
}
/// Original package-visible nullable native read, without touching the frequency cache.
pub fn get_freqs_internal() -> Result<Option<Frequencies>, CallbackFailure> {
    let mut read = Read {
        value: None,
        failure: None,
    };
    unsafe { native_kernel_cpu_bpf_freqs((&mut read as *mut Read<i64>).cast(), receive_longs) };
    if let Some(failure) = read.failure {
        return Err(failure);
    }
    Ok(read.value.map(|array| Arc::new(Mutex::new(array))))
}
fn get_freqs_clusters_internal() -> Result<Option<Clusters>, CallbackFailure> {
    let mut read = Read {
        value: None,
        failure: None,
    };
    unsafe { native_kernel_cpu_bpf_clusters((&mut read as *mut Read<i32>).cast(), receive_ints) };
    if let Some(failure) = read.failure {
        return Err(failure);
    }
    Ok(read.value.map(|array| Arc::new(Mutex::new(array))))
}
/// Original cache: construct outside the short data lock, publish then reread the live field.
pub fn get_freqs() -> Result<Frequencies, CallbackFailure> {
    let existing = FREQUENCIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(value) = existing {
        return Ok(value);
    }
    let Some(value) = get_freqs_internal()? else {
        return Ok(Arc::new(Mutex::new(Box::new([]))));
    };
    let old = FREQUENCIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(value);
    drop(old);
    // Construction invariant: this private field only transitions None->Some, never cleared.
    Ok(FREQUENCIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .expect("published frequency array")
        .clone())
}
/// Same alias and failed-read retry rules for cluster indices.
pub fn get_freqs_clusters() -> Result<Clusters, CallbackFailure> {
    let existing = CLUSTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(value) = existing {
        return Ok(value);
    }
    let Some(value) = get_freqs_clusters_internal()? else {
        return Ok(Arc::new(Mutex::new(Box::new([]))));
    };
    let old = CLUSTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(value);
    drop(old);
    // Same private publication invariant; no consumer can clear the cache field.
    Ok(CLUSTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .expect("published cluster array")
        .clone())
}
/// Original last-index+1, including caller mutation and signed overflow.
pub fn get_clusters() -> Result<i32, CallbackFailure> {
    let array = get_freqs_clusters()?;
    let values = array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(values.last().map_or(0, |last| last.wrapping_add(1)))
}
