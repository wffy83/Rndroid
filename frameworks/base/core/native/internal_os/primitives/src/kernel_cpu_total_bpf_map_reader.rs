// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuTotalBpfMapReader.java
//   Copyright (C) 2020 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_KernelCpuTotalBpfMapReader.cpp
//   Copyright (C) 2020 The Android Open Source Project

//! Original core/java/com/android/internal/os/KernelCpuTotalBpfMapReader.java and
//! core/jni/com_android_internal_os_KernelCpuTotalBpfMapReader.cpp, complete file units.
//!
//! The empty private constructor has no Native state or construction surface. The sole
//! registered readInternal operation calls the original shared libtimeinstate owner;
//! JNI registration and Java array creation/copy are replaced by an owned Rust array.
//! No fields, cache, lock, thread, registration, FD or Binder identity are added here.
//!
//! Holding table: returned array / external owned snapshot / cluster-first milliseconds /
//! caller's final ownership ends. Each successful read returns fresh independent storage;
//! failure remains nullable, while allocation failure propagates the original OOM category.
//! Per-call Read.value and Read.failure ownership is documented on that shared carrier.
use super::kernel_cpu_bpf_tracking::{self, receive_longs, Read};
use native_handler_runtime::CallbackFailure;
#[cfg(not(target_os = "android"))]
use std::ffi::c_void;
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_kernel_cpu_total_bpf_read,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_kernel_cpu_total_bpf_read(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i64, usize) -> bool,
    ) -> bool;
}
fn read_internal() -> Result<Option<Box<[i64]>>, CallbackFailure> {
    let mut result = Read {
        value: None,
        failure: None,
    };
    // SAFETY: this paired C++ bridge calls receive_longs synchronously, at most once,
    // with the live Read<i64> and a valid slice borrowed from its temporary vector.
    // The receiver copies that slice, records allocation failure, and retains no pointer.
    unsafe {
        native_kernel_cpu_total_bpf_read((&mut result as *mut Read<i64>).cast(), receive_longs)
    };
    if let Some(error) = result.failure {
        return Err(error);
    }
    Ok(result.value)
}
/// Original tracking prerequisite and nullable read result; no fabricated empty success.
pub fn read() -> Result<Option<Box<[i64]>>, CallbackFailure> {
    if !kernel_cpu_bpf_tracking::start_tracking() {
        return Ok(None);
    }
    read_internal()
}
