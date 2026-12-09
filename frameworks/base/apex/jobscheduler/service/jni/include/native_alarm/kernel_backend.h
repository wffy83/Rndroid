// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

// Opaque owner for the API-34 AlarmManager timerfd / epoll backend. The object is shared by the
// AlarmManager authority thread and callers reprogramming kernel deadlines; it must be destroyed
// only after the authority thread has stopped waiting.
struct NativeAlarmKernel;

// Creates the existing six-timerfd backend (four public alarm types, SYSTEMTIME, and the
// CLOCK_REALTIME cancel-on-set detector). Retains the original fatal branches for unsupported
// required timerfd clocks; other initialization failures return nullptr.
extern "C" NativeAlarmKernel* native_alarm_kernel_create();

// Releases all timerfds and the epoll descriptor. See the lifetime requirement above.
extern "C" void native_alarm_kernel_destroy(NativeAlarmKernel* kernel);

// Programs the original seconds/nanoseconds deadline. The Rust Injector performs milliseconds
// conversion. Returns zero or positive errno, exactly as the original C++ owner.
extern "C" int32_t native_alarm_kernel_set(NativeAlarmKernel* kernel, int32_t type,
                                          int64_t seconds, int64_t nanoseconds);

// Returns the fired type mask (bit 16 = wall-clock change). EINTR retries the complete original
// wait operation; other failures log and return zero, not an exception that terminates the waiter.
extern "C" int32_t native_alarm_kernel_wait(NativeAlarmKernel* kernel);

// Returns remaining milliseconds, or the original negative syscall result after logging.
extern "C" int64_t native_alarm_kernel_get_next(NativeAlarmKernel* kernel, int32_t type);

// Retained for the API-34 owner contract even though kernel timezone synchronization is disabled
// by default. `minutes_west` has the legacy settimeofday(2) sign convention.
extern "C" int32_t native_alarm_kernel_set_timezone(int32_t minutes_west);
