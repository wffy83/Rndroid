// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstdint>
#include <cstddef>

struct NativeHandlerLooper;

using NativeHandlerFdCallback = int32_t (*)(void* context, int32_t fd, int32_t events);
using NativeHandlerContextRelease = void (*)(void* context);

// Mirrors android_os_MessageQueue's one libutils Looper association per owner thread.
extern "C" NativeHandlerLooper* native_handler_looper_create_current_thread(
        NativeHandlerFdCallback callback, void* context,
        NativeHandlerContextRelease release_context);
extern "C" void native_handler_looper_detach_current_thread(NativeHandlerLooper* looper);
extern "C" void native_handler_looper_destroy(NativeHandlerLooper* looper);
// One retained reference to the existing libutils Looper; null after peer disposal.
extern "C" void* native_handler_looper_acquire_platform(NativeHandlerLooper* looper);
extern "C" void native_handler_looper_release_platform(void* looper);
extern "C" void native_handler_log_callback_failure(const char* operation,
        const uint8_t* description, size_t length, bool in_callback);
extern "C" int32_t native_handler_looper_poll_once(NativeHandlerLooper* looper,
                                                     int32_t timeout_millis);
extern "C" void native_handler_looper_wake(NativeHandlerLooper* looper);
extern "C" bool native_handler_looper_is_polling(NativeHandlerLooper* looper);
extern "C" void native_handler_looper_set_fd_events(NativeHandlerLooper* looper, int32_t fd,
                                                      int32_t events);

// Looper dispatch tracing, slow-log reporting, and the per-thread debug property override.
extern "C" bool native_handler_trace_is_enabled(uint64_t trace_tag);
extern "C" void native_handler_trace_begin(uint64_t trace_tag, const char* name);
extern "C" void native_handler_trace_end(uint64_t trace_tag);
extern "C" void native_handler_log_slow_message(bool delivery, uint64_t duration_millis,
                                                  uint64_t handler_id, int32_t what,
                                                  const char* thread_name);
extern "C" void native_handler_log_delivery_drained();
extern "C" int32_t native_handler_slow_threshold_override(const char* thread_name);

// Android uptime uses CLOCK_MONOTONIC and excludes deep sleep.
extern "C" uint64_t native_handler_uptime_millis();
// Android elapsed realtime uses CLOCK_BOOTTIME and includes deep sleep.
extern "C" uint64_t native_handler_elapsed_realtime_millis();

// HandlerThread / ServiceThread process placement.
extern "C" int32_t native_handler_current_tid();
extern "C" int32_t native_handler_move_thread_to_system_cpuset(int32_t tid);
extern "C" int32_t native_handler_move_thread_to_top_app_sched_group(int32_t tid);
