// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Resolves the original C++ kernel statistics bridge only when a caller reads it.

use crate::native_lazy_cpp::{bind, NativeLibrary};
use std::ffi::{c_char, c_void};

static KERNEL_STATS: NativeLibrary = NativeLibrary::new(c"libnative_l1_kernel_stats_bridge.so");

bind! {
    KERNEL_STATS;
    pub(crate) fn native_kernel_dmabuf_allocations(
        context: *mut c_void,
        begin: unsafe extern "C" fn(*mut c_void, usize) -> bool,
        emit: unsafe extern "C" fn(
            *mut c_void,
            i32,
            *const c_char,
            i32,
            i32,
            i32,
            i32,
            i32,
        ) -> bool,
    ) -> bool;
    pub(crate) fn native_kernel_gpu_allocations(
        context: *mut c_void,
        begin: unsafe extern "C" fn(*mut c_void, usize) -> bool,
        emit: unsafe extern "C" fn(*mut c_void, i32, i32) -> bool,
    ) -> bool;

    pub(crate) fn native_kernel_cpu_bpf_supported() -> bool;
    pub(crate) fn native_kernel_cpu_bpf_start() -> bool;
    pub(crate) fn native_kernel_cpu_bpf_freqs(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool,
    ) -> bool;
    pub(crate) fn native_kernel_cpu_bpf_clusters(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool,
    ) -> bool;

    pub(crate) fn native_kernel_cpu_total_bpf_read(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool,
    ) -> bool;

    pub(crate) fn native_single_process_frequency_count() -> i32;
    pub(crate) fn native_single_process_tracking_start(pid: i32) -> bool;
    pub(crate) fn native_single_process_aggregate(tid: i32) -> bool;
    pub(crate) fn native_single_process_times(
        pid: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, u16, *const u64, usize) -> bool,
    ) -> bool;
    pub(crate) fn native_single_process_error(kind: i32, actual: usize, expected: usize, pid: i32);

    pub(crate) fn native_single_uid_times_mismatch(actual: usize, expected: usize);
    pub(crate) fn native_single_uid_times_ms(
        uid: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u64, usize) -> bool,
    ) -> bool;

    pub(crate) fn native_kernel_cpu_uid_bpf_read(kind: u32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, usize, usize, *const i64, usize, bool) -> bool) -> bool;
    pub(crate) fn native_kernel_cpu_uid_bpf_dimensions(kind: u32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool) -> bool;
    pub(crate) fn native_kernel_cpu_uid_bpf_remove(start: i32, end: i32) -> bool;
}
