// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <utils/SystemClock.h>
#include <utils/Timers.h>
#include <cstdint>
#include <sys/time.h>
#include <type_traits>

// core/jni/android_os_SystemClock.cpp's seven ()J registrations have no object,
// callback, retained reference, lock, Binder identity or permission transition.
// Rust delegates uptimeMillis through uptimeNanos with the same integer division;
// the other six entries below retain the original C++ calls and clock selection.
static_assert(std::is_same<decltype(android::uptimeNanos()), int64_t>::value);
static_assert(std::is_same<decltype(android::elapsedRealtime()), int64_t>::value);
static_assert(std::is_same<decltype(android::elapsedRealtimeNano()), int64_t>::value);
static_assert(std::is_same<decltype(systemTime(SYSTEM_TIME_THREAD)), int64_t>::value);

// CLOCK_BOOTTIME, suspend accounting and log/zero failure stay in shared libutils.
// ABI-INTEROP: android::elapsedRealtime
extern "C" int64_t native_system_clock_elapsed_realtime_millis() {
    return ::android::elapsedRealtime();
}

// ABI-INTEROP: android::elapsedRealtimeNano
extern "C" int64_t native_system_clock_elapsed_realtime_nanos() {
    return ::android::elapsedRealtimeNano();
}

// ABI-INTEROP: android::uptimeNanos
extern "C" int64_t native_system_clock_uptime_nanos() {
    return ::android::uptimeNanos();
}

// ABI-INTEROP: android_os_SystemClock_currentThreadTimeMillis
extern "C" int64_t native_system_clock_current_thread_time_millis() {
    return nanoseconds_to_milliseconds(systemTime(SYSTEM_TIME_THREAD));
}

// ABI-INTEROP: android_os_SystemClock_currentThreadTimeMicro
extern "C" int64_t native_system_clock_current_thread_time_micro() {
    return nanoseconds_to_microseconds(systemTime(SYSTEM_TIME_THREAD));
}

// ABI-INTEROP: android_os_SystemClock_currentTimeMicro
extern "C" int64_t native_system_clock_current_time_micro() {
    struct timeval tv;
    // The JNI entry uses gettimeofday directly, without an errno/exception branch.
    gettimeofday(&tv, nullptr);
    return tv.tv_sec * 1000000LL + tv.tv_usec;
}
