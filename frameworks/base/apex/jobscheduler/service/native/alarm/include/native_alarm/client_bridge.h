// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

struct NativeAlarmCompletion;
struct NativeAlarmListener;
struct AIBinder;

using NativeAlarmFireCallback = void (*)(void* context, NativeAlarmCompletion* completion);
using NativeAlarmContextDestroy = void (*)(void* context);

// Creates one direct-listener Binder token. The context is released after the final Binder strong
// reference disappears, including an alarm callback already in flight.
extern "C" NativeAlarmListener* native_alarm_listener_create(void* context,
                                                             NativeAlarmFireCallback on_alarm,
                                                             NativeAlarmContextDestroy destroy);


// Schedules an exact RTC_WAKEUP alarm for the system package through Android's IAlarmManager.
extern "C" int32_t native_alarm_set_exact_rtc_wakeup(NativeAlarmListener* listener,
                                                     int64_t trigger_wall_time_millis);


// Removes the alarm associated with this exact direct-listener Binder identity.
extern "C" int32_t native_alarm_cancel(NativeAlarmListener* listener);

// Releases the local listener handle. Remote and in-flight Binder references remain valid.
extern "C" void native_alarm_listener_release(NativeAlarmListener* listener);

// Returns one owned BinderNDK reference to the same listener Binder identity.
extern "C" AIBinder* native_alarm_listener_binder(NativeAlarmListener* listener);

// Reports direct-listener completion to AlarmManager. This operation is idempotent.
extern "C" int32_t native_alarm_completion_complete(NativeAlarmCompletion* completion);

// Releases a completion token. Call complete first so AlarmManager can release its wakelock early.
extern "C" void native_alarm_completion_release(NativeAlarmCompletion* completion);

// Read-only protocol/service reachability check used by the Android conformance test.
extern "C" int32_t native_alarm_get_config_version(int32_t* config_version);
