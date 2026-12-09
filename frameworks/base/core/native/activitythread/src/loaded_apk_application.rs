// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! LoadedApk.mApplication and sApplications, alongside the original ActivityThread roots.
use crate::native_activity_thread_package_manager::initial_application::Application;
use once_cell::sync::Lazy;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

// mAllApplications owns every created Application for process lifetime. Weak edges fold the
// Java cycle Application -> base Context -> LoadedApk -> Application without shortening it.
struct LoadedApkApplication(Mutex<Option<Weak<Application>>>);
static APPLICATIONS: Lazy<Mutex<BTreeMap<String, Weak<Application>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

pub(crate) fn native_loaded_apk_application_new() -> *mut c_void {
    Box::into_raw(Box::new(LoadedApkApplication(Mutex::new(None)))).cast()
}

/// # Safety
/// slot is the unique unreleased allocation returned by application_new.
pub(crate) unsafe fn native_loaded_apk_application_release(slot: *mut c_void) {
    drop(Box::from_raw(slot.cast::<LoadedApkApplication>()));
}

/// Returns a borrowed Application kept alive by mAllApplications until process termination.
/// # Safety
/// slot is live. The returned pointer must not be passed to release_application.
pub(crate) unsafe fn native_loaded_apk_application_get(slot: *mut c_void) -> *const c_void {
    (*slot.cast::<LoadedApkApplication>()).0.lock().unwrap_or_else(|e| e.into_inner())
        .as_ref().map_or(std::ptr::null(), |value| value.as_ptr().cast())
}

/// The internal makeApplicationInner cache path; does not create or register an Application.
/// # Safety
/// slot is live; package points to length UTF-8 bytes for this LoadedApk's package name.
/// Call on the original process main thread. Result is borrowed from mAllApplications.
pub(crate) unsafe fn native_loaded_apk_application_cached(
    slot: *mut c_void, package: *const u8, length: usize,
) -> *const c_void {
    let existing = native_loaded_apk_application_get(slot);
    if !existing.is_null() { return existing; }
    let package = std::str::from_utf8(std::slice::from_raw_parts(package, length)).unwrap();
    let applications = APPLICATIONS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(cached) = applications.get(package) else { return std::ptr::null(); };
    if package != "android" {
        crate::native_log_wtf::wtf(crate::native_log_wtf::SYSTEM, "LoadedApk",
            &format!("App instance already created for package={package} instance={:p}", cached.as_ptr()),
            Some(&std::backtrace::Backtrace::force_capture().to_string()));
    }
    *(*slot.cast::<LoadedApkApplication>()).0.lock().unwrap_or_else(|e| e.into_inner()) = Some(cached.clone());
    cached.as_ptr().cast()
}

/// Publishes the newly attached, already registered Application before initial selection.
/// # Safety
/// slot/package follow cached's contract; application is borrowed from mAllApplications.
pub(crate) unsafe fn native_loaded_apk_application_set(
    slot: *mut c_void, package: *const u8, length: usize, application: *const c_void,
) {
    let package = std::str::from_utf8(std::slice::from_raw_parts(package, length)).unwrap();
    Arc::increment_strong_count(application.cast::<Application>());
    let application = Arc::from_raw(application.cast::<Application>());
    let reference = Arc::downgrade(&application);
    *(*slot.cast::<LoadedApkApplication>()).0.lock().unwrap_or_else(|e| e.into_inner()) = Some(reference.clone());
    APPLICATIONS.lock().unwrap_or_else(|e| e.into_inner()).insert(package.to_owned(), reference);
}
