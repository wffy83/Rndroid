// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BestClock.java
//   Copyright (C) 2018 The Android Open Source Project
// frameworks/base/core/java/android/os/SimpleClock.java
//   Copyright (C) 2018 The Android Open Source Project
// frameworks/base/core/java/android/os/SystemClock.java
//   Copyright (C) 2006 The Android Open Source Project

//! `core/java/android/os/SystemClock.java` and its seven original JNI clock getters.
//! Mature clock selection, suspend accounting and failure behavior stay in shared libutils.
//! The getters run synchronously on the calling thread: no fields, retained references,
//! callbacks, locks, worker threads, Binder identity changes or permission checks.
//! Network queries and their Clock sources belong only to the Framework owner; this
//! APP SDK view never links TimeDetector, Parcel or another Framework implementation.
extern "C" {
    fn native_system_clock_elapsed_realtime_millis() -> i64;
    fn native_system_clock_elapsed_realtime_nanos() -> i64;
    fn native_system_clock_uptime_nanos() -> i64;
    fn native_system_clock_current_thread_time_millis() -> i64;
    fn native_system_clock_current_thread_time_micro() -> i64;
    fn native_system_clock_current_time_micro() -> i64;
}

/// Original elapsedRealtimeNanos, including suspend accounting and libutils' error branch.
pub fn elapsed_realtime_nanos() -> i64 { unsafe { native_system_clock_elapsed_realtime_nanos() } }

/// Original uptimeNanos, excluding time in suspend; no consumer-private clock is introduced.
pub fn uptime_nanos() -> i64 { unsafe { native_system_clock_uptime_nanos() } }

/// Original SystemClock.uptimeMillis: libutils uptimeNanos / 1,000,000, truncating toward zero.
/// This is the same shared clock used by Handler, without routing the read through Handler.
pub fn uptime_millis() -> i64 { uptime_nanos() / 1_000_000 }

/// CPU milliseconds consumed by this calling thread; excludes both sleeping and suspend.
/// libutils systemTime's original clock_gettime / zero-initialized-timespec behavior stays put.
pub fn current_thread_time_millis() -> i64 {
    unsafe { native_system_clock_current_thread_time_millis() }
}

/// Original hidden currentThreadTimeMicro, using the same thread CPU clock in microseconds.
pub fn current_thread_time_micro() -> i64 {
    unsafe { native_system_clock_current_thread_time_micro() }
}

/// Original hidden currentTimeMicro: gettimeofday wall time, including its unchecked result.
pub fn current_time_micro() -> i64 { unsafe { native_system_clock_current_time_micro() } }

/// Failure outside SystemClock.sleep's deliberately swallowed InterruptedException branch.
#[derive(Debug)]
pub enum SleepError {
    /// Thread.sleep rejected the caller's duration.
    InvalidDuration(native_thread_client::SleepError),
    /// The original currentThread().interrupt() could not restore the consumed flag.
    InterruptRestoreFailed,
}

impl std::fmt::Display for SleepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SleepError {}

/// Milliseconds since boot, including deep sleep, with the original libutils failure behavior.
pub fn elapsed_realtime() -> i64 { unsafe { native_system_clock_elapsed_realtime_millis() } }

/// Original SystemClock.sleep: uptime deadline, interrupted sleep retry, and final flag restore.
pub fn sleep(millis: i64) -> Result<(), SleepError> {
    let start = uptime_millis();
    let mut duration = millis;
    let mut interrupted = false;
    loop {
        match native_thread_client::sleep(duration, 0) {
            Ok(()) => {}
            Err(native_thread_client::SleepError::Interrupted) => interrupted = true,
            Err(error) => return Err(SleepError::InvalidDuration(error)),
        }
        duration = start.wrapping_add(millis)
            .wrapping_sub(uptime_millis());
        if duration <= 0 { break; }
    }
    if interrupted {
        let failure = native_thread_client::Thread::current().interrupt();
        if !failure.payload.is_null() {
            if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } }
            return Err(SleepError::InterruptRestoreFailed);
        }
    }
    Ok(())
}
