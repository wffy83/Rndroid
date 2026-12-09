// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelAllocationStats.java
//   Copyright (C) 2021 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_KernelAllocationStats.cpp
//   Copyright (C) 2021 The Android Open Source Project

//! Complete com.android.internal.os.KernelAllocationStats.java and original JNI carriers.
//! All libmeminfo/dmabufinfo/procinfo algorithms remain at their C++ owner.
//! The outer private empty constructor has no state or public construction surface.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::{c_char, c_void, CStr},
    sync::Arc,
};
/// Original immutable process DMA-buffer snapshot row.
///
/// Holding table: process_name / nullable UTF-16 member / first cmdline C string /
/// final independent row reference ends. The returned array owns each row and an escaped
/// Arc retains that same row independently until its final reference ends.
/// process_name preserves the existing nullable UTF-16 value channel. Java String object
/// identity is not provided by this channel and has no current product consumer here.
#[derive(Debug)]
pub struct ProcessDmabuf {
    /// UID of the retaining process.
    pub uid: i32,
    /// First NUL-delimited process cmdline, or the constructor's original null.
    pub process_name: Option<Vec<u16>>,
    /// Process oom_score_adj value.
    pub oom_score: i32,
    /// Total retained DMA-buffer size in kB.
    pub retained_size_kb: i32,
    /// Number of retained DMA buffers.
    pub retained_buffers_count: i32,
    /// Size in kB shared with SurfaceFlinger, or with other processes for SurfaceFlinger.
    pub surface_flinger_size_kb: i32,
    /// Number of buffers shared with SurfaceFlinger, or other processes for SurfaceFlinger.
    pub surface_flinger_count: i32,
}
impl ProcessDmabuf {
    /// Original field assignment order; no added checks or normalization.
    pub fn new(
        uid: i32,
        process_name: Option<Vec<u16>>,
        oom_score: i32,
        retained_size_kb: i32,
        retained_buffers_count: i32,
        surface_flinger_size_kb: i32,
        surface_flinger_count: i32,
    ) -> Self {
        Self {
            uid,
            process_name,
            oom_score,
            retained_size_kb,
            retained_buffers_count,
            surface_flinger_size_kb,
            surface_flinger_count,
        }
    }
}
/// Original immutable PID/GPU-memory row; values are native int truncations, already in kB.
/// The row has no reference fields or external resources; the result array and escaped Arcs
/// retain the same row until the last reference is released.
#[derive(Debug)]
pub struct ProcessGpuMem {
    /// PID from the original per-process GPU-memory map.
    pub pid: i32,
    /// Original native value narrowed to the Java int field, already in kB.
    pub gpu_memory_kb: i32,
}
impl ProcessGpuMem {
    /// Original two-argument constructor without validation.
    pub fn new(pid: i32, gpu_memory_kb: i32) -> Self {
        Self { pid, gpu_memory_kb }
    }
}
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_kernel_dmabuf_allocations,
    native_kernel_gpu_allocations,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_kernel_dmabuf_allocations(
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
    fn native_kernel_gpu_allocations(
        context: *mut c_void,
        begin: unsafe extern "C" fn(*mut c_void, usize) -> bool,
        emit: unsafe extern "C" fn(*mut c_void, i32, i32) -> bool,
    ) -> bool;
}
/// Holding table: rows / member array of snapshot rows / synchronous native result /
/// returned array or failure; failure / member original CF / native callback error /
/// moved to the caller or final output drop.
struct Output<T> {
    rows: Vec<Arc<T>>,
    failure: Option<CallbackFailure>,
}
// ABI-INTEROP: ReadProcfsDmaBufs
unsafe extern "C" fn begin_dma(context: *mut c_void, count: usize) -> bool {
    let output = &mut *context.cast::<Output<ProcessDmabuf>>();
    if count > i32::MAX as usize || output.rows.try_reserve_exact(count).is_err() {
        output.failure = Some(native_throwable_sdk::out_of_memory_failure());
        false
    } else {
        true
    }
}
// ABI-INTEROP: ReadProcfsDmaBufs
unsafe extern "C" fn emit_dma(
    context: *mut c_void,
    uid: i32,
    name: *const c_char,
    oom: i32,
    retained_size: i32,
    retained_count: i32,
    shared_size: i32,
    shared_count: i32,
) -> bool {
    let output = &mut *context.cast::<Output<ProcessDmabuf>>();
    // Exact existing NewStringUTF codec, including first-NUL/4-byte and malformed input rules.
    match native_core_libart::native_string_factory_owner::from_platform_c_str(CStr::from_ptr(name))
    {
        Ok(name) => {
            output.rows.push(Arc::new(ProcessDmabuf::new(
                uid,
                Some(name),
                oom,
                retained_size,
                retained_count,
                shared_size,
                shared_count,
            )));
            true
        }
        Err(error) => {
            output.failure = Some(error);
            false
        }
    }
}
// ABI-INTEROP: ReadPerProcessGpuMem
unsafe extern "C" fn begin_gpu(context: *mut c_void, count: usize) -> bool {
    let output = &mut *context.cast::<Output<ProcessGpuMem>>();
    if count > i32::MAX as usize || output.rows.try_reserve_exact(count).is_err() {
        output.failure = Some(native_throwable_sdk::runtime_exception_message(Some(
            &"Cannot create result array"
                .encode_utf16()
                .collect::<Vec<_>>(),
        )));
        false
    } else {
        true
    }
}
// ABI-INTEROP: ReadPerProcessGpuMem
unsafe extern "C" fn emit_gpu(context: *mut c_void, pid: i32, size: i32) -> bool {
    let output = &mut *context.cast::<Output<ProcessGpuMem>>();
    output.rows.push(Arc::new(ProcessGpuMem::new(pid, size)));
    true
}
/// Original nullable DMA read; library failure is None, allocation failures remain real errors.
pub fn get_dmabuf_allocations() -> Result<Option<Vec<Arc<ProcessDmabuf>>>, CallbackFailure> {
    let mut output = Output {
        rows: Vec::new(),
        failure: None,
    };
    let valid = unsafe {
        native_kernel_dmabuf_allocations(
            (&mut output as *mut Output<ProcessDmabuf>).cast(),
            begin_dma,
            emit_dma,
        )
    };
    if let Some(error) = output.failure {
        return Err(error);
    }
    Ok(if valid { Some(output.rows) } else { None })
}
/// Original GPU read ignores the underlying bool and returns the populated (possibly empty) map.
pub fn get_gpu_allocations() -> Result<Vec<Arc<ProcessGpuMem>>, CallbackFailure> {
    let mut output = Output {
        rows: Vec::new(),
        failure: None,
    };
    unsafe {
        native_kernel_gpu_allocations(
            (&mut output as *mut Output<ProcessGpuMem>).cast(),
            begin_gpu,
            emit_gpu,
        )
    };
    if let Some(error) = output.failure {
        return Err(error);
    }
    Ok(output.rows)
}
