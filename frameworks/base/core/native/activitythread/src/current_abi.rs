// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ActivityThread.sCurrentActivityThread reference and stateless selected accessors.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_thread_current_abi;

use std::ffi::c_void;

pub type ProcessName = unsafe extern "C" fn(*mut c_void, bool, *const u16, usize);
/// One retained ActivityThread owner reference; code remains loaded through final release.
/// Callbacks run synchronously on the caller (including a crashing worker), never on H.
/// They must be thread-safe and cannot unwind. No image identity/binding is required to read
/// currentProcessName or stop an absent/inactive profiler.
#[repr(C)]
pub struct Reference {
    pub object: *const c_void,
    pub release: unsafe extern "C" fn(*const c_void),
    pub process_name: unsafe extern "C" fn(*const c_void, *mut c_void, ProcessName),
    /// Selected null/inactive profiler path only. Active tracing requires its original
    /// failure/flush/FD-release implementation and a paired failure-carrying ABI extension.
    pub stop_profiling: unsafe extern "C" fn(*const c_void),
}
extern "C" {
    fn native_activity_thread_current_acquire() -> *const c_void;
    fn native_activity_thread_current_release(current: *const c_void);
    fn native_activity_thread_current_name(current: *const c_void, context: *mut c_void,
        report: ProcessName);
    fn native_activity_thread_current_package_name(current: *const c_void,
        context: *mut c_void, report: ProcessName);
    fn native_activity_thread_current_stop_profiling(current: *const c_void);
}

pub struct Current(*const c_void);
impl Current {
    pub fn get() -> Option<Self> {
        let raw = unsafe { native_activity_thread_current_acquire() };
        if raw.is_null() { None } else { Some(Self(raw)) }
    }
    pub fn process_name(&self) -> Option<Vec<u16>> {
        unsafe extern "C" fn receive(context: *mut c_void, present: bool,
            units: *const u16, length: usize) {
            *context.cast::<Option<Vec<u16>>>() = if !present { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) };
        }
        let mut result = None;
        unsafe { native_activity_thread_current_name(self.0,
            (&mut result as *mut Option<Vec<u16>>).cast(), receive); }
        result
    }
    /// Reads the same retained ActivityThread's nullable bound ApplicationInfo package.
    pub fn package_name(&self) -> Option<Vec<u16>> {
        // API: M:android.app.ActivityThread#currentPackageName()
        unsafe extern "C" fn receive(context: *mut c_void, present: bool,
            units: *const u16, length: usize) {
            *context.cast::<Option<Vec<u16>>>() = if !present { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) };
        }
        let mut result = None;
        unsafe { native_activity_thread_current_package_name(self.0,
            (&mut result as *mut Option<Vec<u16>>).cast(), receive); }
        result
    }
    pub fn stop_profiling(&self) {
        unsafe { native_activity_thread_current_stop_profiling(self.0); }
    }
}
impl Drop for Current {
    fn drop(&mut self) { unsafe { native_activity_thread_current_release(self.0); } }
}
pub fn current_process_name() -> Option<Vec<u16>> {
    Current::get().and_then(|current| current.process_name())
}
/// Original currentPackageName: an absent current object or unbound application is null.
pub fn current_package_name() -> Option<Vec<u16>> {
    Current::get().and_then(|current| current.package_name())
}
