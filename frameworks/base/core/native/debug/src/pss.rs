// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Debug.java
// Copyright (C) 2007 The Android Open Source Project

//! Narrow native client of the API-34 `android.os.Debug.getPss(pid, long[], null)` producer.

#[cfg(not(native_framework_libcore))]
extern crate self as native_debug_pss_client;

/// The four KiB values returned by the original Debug native implementation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PssSample {
    /// Total proportional set size, including swap PSS.
    pub pss: i64,
    /// Unique set size.
    pub uss: i64,
    /// Swap proportional set size.
    pub swap_pss: i64,
    /// Resident set size.
    pub rss: i64,
}

#[cfg(all(target_os = "android", native_framework_libcore))]
crate::native_lazy_cpp::bind! {
    crate::native_lazy_cpp::DEBUG_MEMORY;
    fn native_debug_get_pss(pid: i32) -> PssSample;
    fn native_debug_get_pss_details(pid: i32, output: *mut PssDetails) -> bool;
}

#[cfg(not(all(target_os = "android", native_framework_libcore)))]
extern "C" {
    fn native_debug_get_pss(pid: i32) -> PssSample;
    fn native_debug_get_pss_details(pid: i32, output: *mut PssDetails) -> bool;
}

extern "C" {
    fn getpid() -> i32;
}

#[repr(C)]
#[derive(Default)]
struct PssDetails {
    sample: PssSample,
    memtrack: [i64; 4],
}

/// Reads a process at the original Debug native call site. Smaps failure returns zero.
pub fn get_pss(pid: i32) -> PssSample {
    unsafe { native_debug_get_pss(pid) }
}

/// Original current-process scalar getPss overload.
pub fn get_current_pss() -> i64 { get_pss(unsafe { getpid() }).pss }

/// Original getPss(pid, outUssSwapPssRss, outMemtrack). Outputs are synchronous
/// borrowed slices; only their original bounded prefix is written on success.
/// Failed smaps leaves both arrays unchanged and returns zero, even when memtrack
/// succeeded. HAL-unavailable memtrack reports zero; no uninitialized C++ fields
/// are copied into Native output as the JNI implementation could do.
pub fn get_pss_with_outputs(pid: i32, out_uss_swap_pss_rss: Option<&mut [i64]>,
    out_memtrack: Option<&mut [i64]>) -> i64
{
    let mut output = PssDetails::default();
    if !unsafe { native_debug_get_pss_details(pid, &mut output) } { return 0; }
    if let Some(out) = out_uss_swap_pss_rss {
        let values = [output.sample.uss, output.sample.swap_pss, output.sample.rss];
        let count = out.len().min(values.len());
        out[..count].copy_from_slice(&values[..count]);
    }
    if let Some(out) = out_memtrack {
        let count = out.len().min(output.memtrack.len());
        out[..count].copy_from_slice(&output.memtrack[..count]);
    }
    output.sample.pss
}
