// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/MemInfoReader.java
//   Copyright (C) 2011 The Android Open Source Project

//! core/java/com/android/internal/util/MemInfoReader.java, owned by Framework.
//! All counters and units follow Android 14 Debug; its mature shared C++ collector,
//! VINTF query and cache remain in libnative_debug_memory. No parser or cache is copied.
//! No same-name test exists in coretests, utiltests or CTS. No GC/lifetime difference.

#[cfg(not(native_framework_libcore))]
extern crate self as native_mem_info_reader;
#[cfg(not(native_framework_libcore))]
extern crate native_strictmode_runtime;

mod sdk_owner;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// The original fixed, caller-mutable long[] returned by getRawInfo. Cloning the
/// capability preserves this SAME array, including after the reader is released.
/// End a short array loan before calling the reader or external code.
pub type RawInfo = Arc<Mutex<[i64; crate::native_debug_memory_client::MEMINFO_COUNT]>>;

/// Original per-instance Debug counters; no process-wide memory cache.
/// - infos / member and getRawInfo external loans / same fixed long[] / last holder.
/// The short array lock only protects Native aliases; StrictMode calls run outside it.
#[derive(Default)]
pub struct MemInfoReader { infos: RawInfo }

impl MemInfoReader {
    /// Permit disk reads around Debug.getMemInfo and restore the original policy
    /// in finally. A restore failure replaces an earlier read failure, as in Java.
    pub fn read_mem_info(&self) -> Result<(), CallbackFailure> {
        let policy = crate::native_strictmode_runtime::NativeStrictMode::allow_thread_disk_reads()
            .map_err(crate::native_strictmode_runtime::NativeStrictModeError::into_callback_failure)?;
        let read = {
            let mut infos = self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_debug_memory_client::get_mem_info(&mut infos)
        }.map_err(|_| native_throwable_sdk::runtime_exception_message(Some(&[
            83,121,115,77,101,109,73,110,102,111,32,114,101,97,100,32,102,97,105,108,101,100])));
        policy.finish().map_err(crate::native_strictmode_runtime::NativeStrictModeError::into_callback_failure)?;
        read
    }
    /// Original getTotalSize, in bytes, with signed-long wrapping multiplication.
    pub fn total_size(&self) -> i64 { self.total_size_kb().wrapping_mul(1024) }
    /// Original getFreeSize, in bytes.
    pub fn free_size(&self) -> i64 { self.free_size_kb().wrapping_mul(1024) }
    /// Original getCachedSize, in bytes.
    pub fn cached_size(&self) -> i64 { self.cached_size_kb().wrapping_mul(1024) }
    /// Original getKernelUsedSize, in bytes.
    pub fn kernel_used_size(&self) -> i64 { self.kernel_used_size_kb().wrapping_mul(1024) }
    /// Original getTotalSizeKb.
    pub fn total_size_kb(&self) -> i64 { self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[0] }
    /// Original getFreeSizeKb.
    pub fn free_size_kb(&self) -> i64 { self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[1] }
    /// Only KReclaimable==0 selects the old-kernel fallback; mapped pages subtract.
    pub fn cached_size_kb(&self) -> i64 {
        let infos = self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let reclaimable = if infos[15] == 0 { infos[6] } else { infos[15] };
        infos[2].wrapping_add(reclaimable).wrapping_add(infos[3]).wrapping_sub(infos[11])
    }
    /// Vmap stacks already contribute to VmallocUsed. End the data loan before
    /// Debug's original shared C++ VINTF query, preserving its fatal failure.
    pub fn kernel_used_size_kb(&self) -> i64 {
        let size = {
            let infos = self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            infos[4].wrapping_add(infos[7]).wrapping_add(infos[12]).wrapping_add(infos[13])
        };
        if crate::native_debug_memory_client::is_vmap_stack() { size }
        else { size.wrapping_add(self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[14]) }
    }
    /// Original getSwapTotalSizeKb.
    pub fn swap_total_size_kb(&self) -> i64 { self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[8] }
    /// Original getSwapFreeSizeKb.
    pub fn swap_free_size_kb(&self) -> i64 { self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[9] }
    /// Original getZramTotalSizeKb.
    pub fn zram_total_size_kb(&self) -> i64 { self.infos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[10] }
    /// Original getRawInfo: mutable same-array alias, never a counters snapshot.
    pub fn raw_info(&self) -> RawInfo { self.infos.clone() }
}
