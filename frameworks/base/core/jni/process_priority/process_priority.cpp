/* Copyright (C) 2006 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
// Existing host-only Process harness. It does not emulate Android scheduling.
// Every device implementation now comes from original android_util_Process.cpp.
#include <cstdint>
#include <sys/syscall.h>
#include <unistd.h>
using Report = void (*)(void*, const char*, const char*);
// ABI-INTEROP: android_os_Process_setThreadGroupAndCpuset
extern "C" void native_process_set_thread_group_impl(int32_t, int32_t, bool, void*, Report) {}
// ABI-INTEROP: android_os_Process_setThreadScheduler
extern "C" void native_process_set_thread_scheduler_impl(int32_t, int32_t, int32_t, void*, Report) {}
// ABI-INTEROP: android_os_Process_setThreadPriority
extern "C" void native_process_set_thread_priority_impl(int32_t, int32_t, void*, Report) {}
// ABI-INTEROP: android_os_Process_setCallingThreadPriority
extern "C" void native_process_set_current_thread_priority_impl(int32_t, void*, Report) {}
// ABI-INTEROP: android_os_Process_setCallingThreadPriority
extern "C" int32_t native_process_my_tid_impl() { return static_cast<int32_t>(syscall(SYS_gettid)); }
// ABI-INTEROP: android_os_Process_getThreadPriority
extern "C" void native_process_get_thread_priority_impl(int32_t, int32_t* output, void*, Report) { *output = 0; }
// ABI-INTEROP: android_os_Process_setCanSelfBackground
extern "C" void native_process_set_can_self_background_impl(bool) {}
