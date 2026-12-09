// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemClockTime.java
// Copyright 2022 The Android Open Source Project

//! SystemClockTime's process-shared clock-setting, confidence and debug-log owner.
//! Boot lower-bound initialization uses original SystemProperties, Environment/File and Build.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::sync::{atomic::{AtomicI32, Ordering}, Arc};

static MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
// Access is serialized by the original class monitor; the atomic only permits shared Rust access.
static CONFIDENCE: AtomicI32 = AtomicI32::new(0);
static LOG: Lazy<native_framework::LocalLog> = Lazy::new(||
    native_framework::LocalLog::with_utc_timestamps(30));
static NATIVE_DATA: Lazy<usize> = Lazy::new(|| {
    Lazy::force(&LOG);
    // The original sNativeData retains this handle until process exit; no per-call allocation.
    unsafe { native_system_clock_time_impl_init() }
});

extern "C" {
    fn native_system_clock_time_impl_init() -> usize;
    fn native_system_clock_time_impl_set(data: usize, millis: i64) -> i32;
}
enum InitializationCause {
    Property(native_framework::native_system_properties::Error),
    Root(native_framework::native_environment_root::Failure),
    Build(native_framework::native_build_time::Error),
}
impl std::fmt::Display for InitializationCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Property(cause) => std::fmt::Display::fmt(cause, f),
            Self::Root(cause) => std::fmt::Display::fmt(cause, f),
            Self::Build(cause) => std::fmt::Display::fmt(cause, f),
        }
    }
}

fn initialize() -> Result<(), InitializationCause> {
    Lazy::force(&NATIVE_DATA);
    // Java evaluates arguments left-to-right. Build.TIME is its independent decimal snapshot;
    // SystemProperties.getLong is a live native ParseInt read, not that snapshot's parser.
    let property_time = native_framework::native_system_properties::get_long("ro.build.date.utc", -1)
        .map_err(InitializationCause::Property)?.wrapping_mul(1000);
    let root_time = native_framework::native_environment_root::last_modified().map_err(InitializationCause::Root)?;
    let build_time = native_framework::native_build_time::time().map_err(InitializationCause::Build)?;
    let lower_bound = property_time.max(root_time.max(build_time));
    let now = native_system_time::current_time_millis();
    if now < lower_bound {
        let message = format!("Current time only {now}, advancing to build time {lower_bound}");
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "SystemClockTime", &message);
        set_time_and_confidence(lower_bound, TIME_CONFIDENCE_LOW, &message);
    }
    Ok(())
}

/// Retains the original value and any filesystem policy exception.
#[derive(Clone)]
pub struct InitializationFailure(Arc<InitializationCause>);

impl PartialEq for InitializationFailure {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for InitializationFailure {}
impl std::fmt::Debug for InitializationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for InitializationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}
impl std::error::Error for InitializationFailure {}

/// Applies the original boot lower bound, allowing File policy callbacks.
pub fn initialize_if_required() -> Result<(), InitializationFailure> {
    initialize().map_err(|cause| InitializationFailure(Arc::new(cause)))
}

const TIME_CONFIDENCE_LOW: i32 = 0;
/// Original high confidence used by Alarm's permission-checked API.
pub const TIME_CONFIDENCE_HIGH: i32 = 100;

/// Updates confidence and the audit log even if the native set returns -1.
pub fn set_time_and_confidence(millis: i64, confidence: i32, message: &str) {
    let data = *NATIVE_DATA;
    let _monitor = MONITOR.lock();
    let _ = unsafe { native_system_clock_time_impl_set(data, millis) };
    CONFIDENCE.store(confidence, Ordering::Relaxed);
    LOG.log(message).expect("constant UTC LocalLog has no default-zone failure");
}

/// Sets confidence and logs the reason under the class monitor.
#[allow(dead_code)]
pub fn set_confidence(confidence: i32, message: &str) {
    Lazy::force(&NATIVE_DATA);
    let _monitor = MONITOR.lock();
    CONFIDENCE.store(confidence, Ordering::Relaxed);
    LOG.log(message).expect("constant UTC LocalLog has no default-zone failure");
}

/// Reads the process-local confidence under the same class monitor.
#[allow(dead_code)]
pub fn time_confidence() -> i32 {
    Lazy::force(&NATIVE_DATA);
    let _monitor = MONITOR.lock();
    CONFIDENCE.load(Ordering::Relaxed)
}

/// Adds a log entry under the LocalLog lock only.
pub fn add_debug_log_entry(message: &str) {
    Lazy::force(&NATIVE_DATA);
    LOG.log(message).expect("constant UTC LocalLog has no default-zone failure");
}

/// Reads the original ordered LocalLog dump.
#[allow(dead_code)]
pub fn dump() -> String {
    Lazy::force(&NATIVE_DATA);
    let mut bytes = Vec::new();
    LOG.dump("", &mut bytes).expect("writing LocalLog to Vec cannot fail");
    String::from_utf8(bytes).expect("LocalLog writes UTF-8")
}
