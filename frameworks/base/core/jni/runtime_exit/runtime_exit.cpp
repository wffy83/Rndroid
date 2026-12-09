/* Copyright (C) 2006 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
#define LOG_TAG "AndroidRuntime"
#include <android_runtime/native_exit.h>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <log/log.h>
#include <pthread.h>
#include <unistd.h>

namespace {
std::atomic<bool> exit_without_cleanup{false};
void (*exit_callback)(int) = nullptr;
char* argument_block = nullptr;
size_t argument_block_length = 0;
}
extern "C" void native_android_runtime_set_argument_block(char* start, size_t length) noexcept {
    argument_block = start;
    argument_block_length = length;
}
extern "C" int native_android_runtime_set_arg_v0(const char* name) noexcept {
    if (argument_block == nullptr || argument_block_length == 0) return -3;
    // AndroidRuntime.cpp setArgv0(name, true): tail 15 bytes for the kernel task name, then
    // replace the complete original argv block and update bionic's program-name pointer.
    const size_t length = strlen(name);
    pthread_setname_np(pthread_self(), length < 15 ? name : name + length - 15);
    memset(argument_block, 0, argument_block_length);
    snprintf(argument_block, argument_block_length, "%s", name);
#if defined(__BIONIC__)
    setprogname(argument_block);
#endif
    return 0;
}
extern "C" void native_android_runtime_set_on_exit(void (*callback)(int)) noexcept {
    exit_callback = callback;
}
extern "C" void native_android_runtime_set_exit_without_cleanup(bool value) noexcept {
    exit_without_cleanup.store(value, std::memory_order_relaxed);
}
extern "C" [[noreturn]] void native_android_runtime_exit(int status) noexcept {
    // AndroidRuntime::exit. The original AppRuntime callback remains in the launcher;
    // no Binder authority or hook-list execution is moved into this owner.
    if (exit_without_cleanup.load(std::memory_order_relaxed)) {
        ALOGI("VM exiting with result code %d, cleanup skipped.", status);
    } else {
        ALOGI("VM exiting with result code %d.", status);
        if (exit_callback != nullptr) exit_callback(status);
    }
    ::_exit(status);
}
