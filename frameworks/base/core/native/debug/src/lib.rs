// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Debug.java
//   Copyright (C) 2007 The Android Open Source Project

//! API-34 android.os.Debug's original Native memory/process/FD/backtrace methods.
//! The mature C++ owners remain in the existing shared libnative_debug_memory.
//! This completes android_os_Debug.cpp's Native responsibilities, not Debug.java:
//! ART/class/GC APIs and the three JNI Binder-peer counters retire with the VM.

#[cfg(not(native_framework_libcore))]
extern crate self as native_debug_memory_client;

use std::ffi::c_void;

#[cfg(native_framework_libcore)]
pub use crate::native_debug_pss_client as pss;
#[cfg(not(native_framework_libcore))]
pub mod pss;

/// Original Debug native failure category and message, without Java exception objects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugError {
    /// Original NullPointerException; None means ScopedUtfChars' absent message.
    NullPointer(Option<&'static str>),
    /// Original RuntimeException prefix.
    Runtime(&'static str),
    /// Allocation of the actual UTF-16 result failed.
    OutOfMemory,
}
impl std::fmt::Display for DebugError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullPointer(message) => f.write_str(message.unwrap_or("NullPointerException")),
            Self::Runtime(message) => f.write_str(message),
            Self::OutOfMemory => f.write_str("OutOfMemoryError"),
        }
    }
}
impl std::error::Error for DebugError {}

/// Original nine signed 32-bit counters, measured in KiB.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapStats {
    /// Proportional set size.
    pub pss: i32,
    /// Swappable portion of PSS.
    pub swappable_pss: i32,
    /// Resident set size.
    pub rss: i32,
    /// Private dirty pages.
    pub private_dirty: i32,
    /// Shared dirty pages.
    pub shared_dirty: i32,
    /// Private clean pages.
    pub private_clean: i32,
    /// Shared clean pages.
    pub shared_clean: i32,
    /// Swapped-out pages.
    pub swapped_out: i32,
    /// Proportional swapped-out pages.
    pub swapped_out_pss: i32,
}

/// Debug.MemoryInfo's original core and detail categories. Dalvik category names remain
/// observable accounting labels; they do not introduce a Java runtime dependency.
/// Holding table: heaps / owned inline values / original 35 accounting categories /
/// MemoryInfo destruction. No Java fields, arrays, peers or C++ pointers are retained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryInfo {
    heaps: [HeapStats; 35],
    /// Original collector's observed swap-PSS flag, not an inferred kernel capability.
    pub has_swapped_out_pss: bool,
}

impl Default for MemoryInfo {
    fn default() -> Self {
        Self { heaps: [HeapStats::default(); 35], has_swapped_out_pss: false }
    }
}

impl MemoryInfo {
    /// Aggregate non-Dalvik, non-native-heap accounting.
    pub fn other(&self) -> &HeapStats { &self.heaps[0] }
    /// Original Dalvik heap accounting category.
    pub fn dalvik(&self) -> &HeapStats { &self.heaps[1] }
    /// Native heap accounting category.
    pub fn native(&self) -> &HeapStats { &self.heaps[2] }
    /// Original otherStats categories, excluding the three aggregate heaps.
    pub fn detail_categories(&self) -> &[HeapStats] { &self.heaps[3..] }
}

extern "C" {
    fn getpid() -> i32;
}

macro_rules! memory_entries {
    ($($entries:tt)*) => {
        #[cfg(all(target_os = "android", native_framework_libcore))]
        crate::native_lazy_cpp::bind! { crate::native_lazy_cpp::DEBUG_MEMORY; $($entries)* }
        #[cfg(not(all(target_os = "android", native_framework_libcore)))]
        extern "C" { $($entries)* }
    };
}

memory_entries! {
    fn native_debug_get_memory_info(pid: i32, stats: *mut HeapStats, swap: *mut bool) -> bool;
    fn native_debug_get_mem_info(info: *mut i64) -> bool;
    fn native_debug_is_vmap_stack() -> bool;
    fn native_debug_native_heap_size() -> i64;
    fn native_debug_native_heap_allocated_size() -> i64;
    fn native_debug_native_heap_free_size() -> i64;
    fn native_debug_binder_sent_transactions() -> i32;
    fn native_debug_binder_received_transactions() -> i32;
    fn native_debug_dump_native_heap(fd: i32, malloc_xml: bool) -> i32;
    fn native_debug_dump_native_backtrace(pid: i32, filename: *const u16,
        length: usize, timeout_secs: i32) -> bool;
    fn native_debug_unreachable_memory(limit: i32, contents: bool, context: *mut c_void,
        allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u16) -> bool;
    fn native_debug_zram_free_kb() -> i64;
    fn native_debug_ion_heaps_size_kb() -> i64;
    fn native_debug_dmabuf_total_exported_kb() -> i64;
    fn native_debug_dmabuf_heap_total_exported_kb() -> i64;
    fn native_debug_ion_pools_size_kb() -> i64;
    fn native_debug_dmabuf_heap_pools_size_kb() -> i64;
    fn native_debug_gpu_private_memory_kb() -> i64;
    fn native_debug_dmabuf_mapped_size_kb() -> i64;
    fn native_debug_gpu_total_usage_kb() -> i64;
}

/// API-34 Debug.MEMINFO_COUNT, including ZRAM at index 10.
pub const MEMINFO_COUNT: usize = 26;

/// Original Debug.isVmapStack, including its shared C++ cache and fatal failed config query.
pub fn is_vmap_stack() -> bool { unsafe { native_debug_is_vmap_stack() } }

/// Debug.getMemInfo through its original shared C++ collector. The original RuntimeException
/// on a failed system read is kept distinct from a legitimate all-zero observation.
pub fn get_mem_info(info: &mut [i64; MEMINFO_COUNT]) -> Result<(), DebugError> {
    get_mem_info_into(Some(info))
}

/// Original nullable/variable-length long[] boundary. A longer tail stays untouched;
/// validation precedes the system read and a failed read leaves all output intact.
pub fn get_mem_info_into(info: Option<&mut [i64]>) -> Result<(), DebugError> {
    let info = info.ok_or(DebugError::NullPointer(Some("out == null")))?;
    if info.len() < MEMINFO_COUNT { return Err(DebugError::Runtime("outLen < MEMINFO_COUNT")); }
    if unsafe { native_debug_get_mem_info(info.as_mut_ptr()) } { Ok(()) }
    else { Err(DebugError::Runtime("SysMemInfo read failed")) }
}

/// Returns the original collection result. A failed smaps read leaves the supplied object
/// unchanged; memtrack failure alone still permits the successfully collected smaps result.
pub fn get_memory_info(pid: i32, info: &mut MemoryInfo) -> bool {
    // The shared C++ ABI fills exactly 35 HeapStats and one bool, only on successful collection.
    unsafe { native_debug_get_memory_info(pid, info.heaps.as_mut_ptr(),
        &mut info.has_swapped_out_pss) }
}

/// Original current-process void overload: failed collection does not clear the object.
pub fn get_current_memory_info(info: &mut MemoryInfo) {
    get_memory_info(unsafe { getpid() }, info);
}

/// Allocator's original mallinfo().usmblks, in bytes.
pub fn get_native_heap_size() -> i64 { unsafe { native_debug_native_heap_size() } }
/// Allocator's original mallinfo().uordblks, in bytes.
pub fn get_native_heap_allocated_size() -> i64 {
    unsafe { native_debug_native_heap_allocated_size() }
}
/// Allocator's original mallinfo().fordblks, in bytes.
pub fn get_native_heap_free_size() -> i64 { unsafe { native_debug_native_heap_free_size() } }
/// Original /proc/binder/stats query, including -1 when unreadable or absent.
pub fn get_binder_sent_transactions() -> i32 { unsafe { native_debug_binder_sent_transactions() } }
/// Original /proc/binder/stats query, including -1 when unreadable or absent.
pub fn get_binder_received_transactions() -> i32 {
    unsafe { native_debug_binder_received_transactions() }
}

fn dump_allocator(fd: Option<i32>, malloc_xml: bool) -> Result<(), DebugError> {
    let fd = fd.ok_or(DebugError::NullPointer(Some("fd == null")))?;
    match unsafe { native_debug_dump_native_heap(fd, malloc_xml) } {
        0 => Ok(()),
        1 => Err(DebugError::Runtime("Invalid file descriptor")),
        2 => Err(DebugError::Runtime("dup() failed")),
        3 => Err(DebugError::Runtime("fdopen() failed")),
        _ => unreachable!("original Debug openFile result"),
    }
}
/// Original native heap dump. The caller keeps its original FD alive for this
/// synchronous borrow; C++ owns/closes only its CLOEXEC duplicate, including failure.
/// A disabled malloc-debug writer logs its original error and still returns normally.
pub fn dump_native_heap(fd: Option<i32>) -> Result<(), DebugError> { dump_allocator(fd, false) }
/// Original malloc XML dump, with the same borrowed FD and duplicate ownership.
pub fn dump_native_malloc_info(fd: Option<i32>) -> Result<(), DebugError> { dump_allocator(fd, true) }

/// Original debuggerd Native trace: same PID, timeout, append/no-follow flags,
/// permissions, fdatasync and close. UTF-16 is borrowed only for this call and uses
/// the original shared platform codec, preserving isolated surrogates and encoded NUL.
pub fn dump_native_backtrace_to_file_timeout(pid: i32, filename: Option<&[u16]>,
    timeout_secs: i32) -> Result<bool, DebugError>
{
    let filename = filename.ok_or(DebugError::NullPointer(None))?;
    Ok(unsafe { native_debug_dump_native_backtrace(pid, filename.as_ptr(), filename.len(), timeout_secs) })
}

/// Original libmemunreachable diagnostic, including its real temporary process and
/// thread-capture behavior. The signed limit converts to size_t in the original C++
/// owner. Its UTF-16 result is owned by the caller; no C++ string escapes the call.
pub fn get_unreachable_memory(limit: i32, contents: bool) -> Result<Vec<u16>, DebugError> {
    // ABI-INTEROP: android_os_Debug_getUnreachableMemory
    unsafe extern "C" fn allocate(context: *mut c_void, count: usize) -> *mut u16 {
        let output = &mut *context.cast::<Vec<u16>>();
        if output.try_reserve_exact(count).is_err() { return std::ptr::null_mut(); }
        output.resize(count, 0);
        output.as_mut_ptr()
    }
    let mut output = Vec::<u16>::new();
    if unsafe { native_debug_unreachable_memory(limit, contents,
        (&mut output as *mut Vec<u16>).cast(), allocate) }
    { Ok(output) } else { Err(DebugError::OutOfMemory) }
}

/// Original SwapFree scan; returns zero when no matching readable value exists.
pub fn get_zram_free_kb() -> i64 { unsafe { native_debug_zram_free_kb() } }
/// Original libmeminfo ION query; -1 means unavailable.
pub fn get_ion_heaps_size_kb() -> i64 { unsafe { native_debug_ion_heaps_size_kb() } }
/// Original shared dmabuf sysfs query; -1 means unavailable.
pub fn get_dmabuf_total_exported_kb() -> i64 { unsafe { native_debug_dmabuf_total_exported_kb() } }
/// Original libmeminfo dmabuf heap query; -1 means unavailable.
pub fn get_dmabuf_heap_total_exported_kb() -> i64 {
    unsafe { native_debug_dmabuf_heap_total_exported_kb() }
}
/// Original libmeminfo ION pool query; -1 means unavailable.
pub fn get_ion_pools_size_kb() -> i64 { unsafe { native_debug_ion_pools_size_kb() } }
/// Original libmeminfo dmabuf pool query; -1 means unavailable.
pub fn get_dmabuf_heap_pools_size_kb() -> i64 { unsafe { native_debug_dmabuf_heap_pools_size_kb() } }
/// Original global PID-0 memtrack query and API-level support check.
pub fn get_gpu_private_memory_kb() -> i64 { unsafe { native_debug_gpu_private_memory_kb() } }
/// Original /proc map-reference accumulation using libdmabufinfo's DmaBuffer set.
pub fn get_dmabuf_mapped_size_kb() -> i64 { unsafe { native_debug_dmabuf_mapped_size_kb() } }
/// Original libmeminfo total GPU usage query; -1 means unavailable.
pub fn get_gpu_total_usage_kb() -> i64 { unsafe { native_debug_gpu_total_usage_kb() } }
