// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ProcessCpuTracker.java
//   Copyright (C) 2007 The Android Open Source Project

//! Narrow in-process client of the shared ProcessCpuTracker owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_process_cpu_tracker_client;
#[cfg(not(native_framework_libcore))]
extern crate native_process_cpu_tracker;

use std::ffi::c_void;
use std::ptr::NonNull;

#[derive(Clone, Debug)]
pub struct ProcessStats {
    pub pid: i32,
    pub uid: i32,
    pub name: String,
    pub vsize: u64,
    pub rel_utime: i32,
    pub rel_stime: i32,
    pub rel_minfaults: i32,
    pub rel_majfaults: i32,
    pub working: bool,
    pub active: bool,
    pub added: bool,
}

#[derive(Clone, Debug)]
pub struct CpuSnapshot {
    pub good: bool,
    pub times: [i32; 6],
    pub stats: Vec<ProcessStats>,
}

#[cfg(native_framework_libcore)]
use crate::native_process_cpu_tracker::{
    native_process_cpu_tracker_create,
    native_process_cpu_tracker_release,
    native_process_cpu_tracker_snapshot,
    native_process_cpu_tracker_working_pids,
    native_process_cpu_tracker_pid_cpu_time,
};
extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_process_cpu_tracker_create(include_threads: bool) -> *mut c_void;
    #[cfg(not(native_framework_libcore))]
    fn native_process_cpu_tracker_release(raw: *mut c_void);
    #[cfg(not(native_framework_libcore))]
    fn native_process_cpu_tracker_snapshot(raw: *const c_void, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32, i32, *const u8, usize, u64,
            i32, i32, i32, i32, bool, bool, bool),
        times: *mut i32) -> bool;
    #[cfg(not(native_framework_libcore))]
    fn native_process_cpu_tracker_working_pids(raw: *const c_void, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32));
    #[cfg(not(native_framework_libcore))]
    fn native_process_cpu_tracker_pid_cpu_time(raw: *const c_void, pid: i32) -> i64;
    fn native_process_cpu_tracker_pid_delay_time(raw: *const c_void, pid: i32) -> i64;
    fn native_process_cpu_tracker_print_current_state(raw: *const c_void, now: i64)
        -> *mut c_void;
    fn native_process_cpu_tracker_print_result_view(raw: *const c_void,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool;
    fn native_process_cpu_tracker_print_result_release(raw: *mut c_void);
}

/// Retains the original formatter failure in the shared tracker owner until reporting ends.
#[derive(Debug)]
pub struct CpuPrintError(NonNull<c_void>);
// A failed print outcome is immutable; its shared owner releases it only after the last report.
unsafe impl Send for CpuPrintError {}
unsafe impl Sync for CpuPrintError {}
impl std::fmt::Display for CpuPrintError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut detail = String::new();
        unsafe { native_process_cpu_tracker_print_result_view(self.0.as_ptr(),
            (&mut detail as *mut String).cast(), collect_text); }
        out.write_str(&detail)
    }
}
impl std::error::Error for CpuPrintError {}
impl Drop for CpuPrintError {
    fn drop(&mut self) {
        unsafe { native_process_cpu_tracker_print_result_release(self.0.as_ptr()); }
    }
}

unsafe extern "C" fn collect_text(context: *mut c_void, text: *const u8, length: usize) {
    *context.cast::<String>() = String::from_utf8_lossy(
        std::slice::from_raw_parts(text, length)).into_owned();
}

/// Caller supplies the original ProcessCpuTracker monitor; the shared owner holds all samples.
pub struct ProcessCpuTracker(NonNull<c_void>);
unsafe impl Send for ProcessCpuTracker {}
unsafe impl Sync for ProcessCpuTracker {}

impl ProcessCpuTracker {
    pub fn new(include_threads: bool) -> Self {
        #[cfg(native_framework_libcore)]
        let raw = native_process_cpu_tracker_create(include_threads);
        #[cfg(not(native_framework_libcore))]
        let raw = unsafe { native_process_cpu_tracker_create(include_threads) };
        Self(NonNull::new(raw).expect("ProcessCpuTracker constructor failed"))
    }
    /// Borrows the exact same owner allocation issued by this client's constructor.
    /// Keep this client and the original external monitor alive through the ordinary
    /// Rust owner reader's return; the pointer transfers no ownership and cannot escape.
    pub fn owner_handle(&self) -> *const c_void { self.0.as_ptr() }
    pub fn init(&self) -> Result<(), native_handler_runtime::CallbackFailure> { unsafe { crate::native_process_cpu_tracker::init(self.0.as_ptr()) } }
    pub fn update(&self) -> Result<(), native_handler_runtime::CallbackFailure> { unsafe { crate::native_process_cpu_tracker::update(self.0.as_ptr()) } }
    pub fn snapshot(&self) -> CpuSnapshot {
        let mut stats = Vec::new();
        let mut times = [0; 6];
        let good = unsafe { native_process_cpu_tracker_snapshot(self.0.as_ptr(),
            (&mut stats as *mut Vec<ProcessStats>).cast(), collect, times.as_mut_ptr()) };
        CpuSnapshot { good, times, stats }
    }
    /// Android 14 `countWorkingStats/getWorkingStats`'s shared, stable load order.
    pub fn working_pids(&self) -> Vec<i32> {
        unsafe extern "C" fn emit(context: *mut c_void, pid: i32) {
            (*context.cast::<Vec<i32>>()).push(pid);
        }
        let mut pids = Vec::new();
        unsafe { native_process_cpu_tracker_working_pids(self.0.as_ptr(),
            (&mut pids as *mut Vec<i32>).cast(), emit); }
        pids
    }
    pub fn cpu_time_for_pid(&self, pid: i32) -> i64 {
        unsafe { native_process_cpu_tracker_pid_cpu_time(self.0.as_ptr(), pid) }
    }
    pub fn cpu_delay_time_for_pid(&self, pid: i32) -> i64 {
        unsafe { native_process_cpu_tracker_pid_delay_time(self.0.as_ptr(), pid) }
    }
    /// Android 14 `printCurrentState(now)` after the caller's original update sequence.
    pub fn print_current_state(&self, now: i64) -> Result<String, CpuPrintError> {
        let result = NonNull::new(unsafe {
            native_process_cpu_tracker_print_current_state(self.0.as_ptr(), now)
        }).expect("ProcessCpuTracker print result");
        let mut report = String::new();
        let success = unsafe { native_process_cpu_tracker_print_result_view(result.as_ptr(),
            (&mut report as *mut String).cast(), collect_text) };
        if success {
            unsafe { native_process_cpu_tracker_print_result_release(result.as_ptr()); }
            Ok(report)
        } else { Err(CpuPrintError(result)) }
    }
}

unsafe extern "C" fn collect(context: *mut c_void, pid: i32, uid: i32,
    name: *const u8, name_len: usize, vsize: u64, rel_utime: i32, rel_stime: i32,
    rel_minfaults: i32, rel_majfaults: i32, working: bool, active: bool, added: bool) {
    let stats = &mut *context.cast::<Vec<ProcessStats>>();
    let name = String::from_utf8_lossy(std::slice::from_raw_parts(name, name_len)).into_owned();
    stats.push(ProcessStats { pid, uid, name, vsize, rel_utime, rel_stime,
        rel_minfaults, rel_majfaults, working, active, added });
}

impl Drop for ProcessCpuTracker {
    fn drop(&mut self) { unsafe { native_process_cpu_tracker_release(self.0.as_ptr()); } }
}
