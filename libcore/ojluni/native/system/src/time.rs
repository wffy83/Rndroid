// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.lang.System.currentTimeMillis: the original native gettimeofday operation, without JVM/JNI.
//! No cache, initialization, clock service, replacement time source or failure readiness gate.

/// Original System.c clock_gettime(CLOCK_MONOTONIC), not wall time or elapsed realtime.
// API: M:java.lang.System#nanoTime()
#[no_mangle]
pub extern "C" fn native_system_nano_time() -> i64 { nano_time() }

/// Original monotonic clock read with signed-long wrap semantics.
#[allow(clippy::unnecessary_cast)]
pub fn nano_time() -> i64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time); }
    (time.tv_sec as i64).wrapping_mul(1_000_000_000).wrapping_add(time.tv_nsec as i64)
}

/// Original System.c -> JVM_CurrentTimeMillis calculation, returned through a narrow C ABI.
// API: M:java.lang.System#currentTimeMillis()
#[no_mangle]
pub extern "C" fn native_system_current_time_millis() -> i64 { current_time_millis() }

/// Original wall-clock read for same-cohort platform Rust callers.
#[allow(clippy::unnecessary_cast)] // timeval is 32-bit on Android x86, 64-bit on x86_64.
pub fn current_time_millis() -> i64 {
    let mut time = libc::timeval { tv_sec: 0, tv_usec: 0 };
    // Original ignores the return value; there is no Java exception or "owner unavailable" path.
    unsafe { libc::gettimeofday(&mut time, std::ptr::null_mut()); }
    (time.tv_sec as i64).wrapping_mul(1000).wrapping_add(time.tv_usec as i64 / 1000)
}
