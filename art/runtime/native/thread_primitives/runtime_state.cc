/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

// ART Runtime's selected process flags, not java.lang.Runtime's shutdown-hook state.
// Kept with ART's native Thread infrastructure, as in the original libart module. No new
// runtime supervisor, thread registry or process authority is introduced here.
#include "native_runtime_state.h"
#include <atomic>
#include <unistd.h>
#include <android-base/logging.h>
#include "base/fast_exit.h"

namespace {
std::atomic<bool> is_zygote{false};
std::atomic<bool> zygote_no_threads{false};
// Runtime::default_stack_size_, initialized from the original -Xss option. Zero is the
// original default, not pthread's platform default. Startup writes before creating threads.
std::atomic<size_t> default_stack_size{0};
// Original Runtime::exit_, installed during startup, inherited across fork.
void (*exit_hook)(int) = nullptr;
}
extern "C" void native_art_runtime_set_zygote(bool value) noexcept {
    is_zygote.store(value, std::memory_order_relaxed);
}
extern "C" bool native_art_runtime_is_zygote() noexcept {
    return is_zygote.load(std::memory_order_relaxed);
}
extern "C" void native_art_runtime_set_zygote_no_thread_section(bool value) noexcept {
    zygote_no_threads.store(value, std::memory_order_relaxed);
}
extern "C" bool native_art_runtime_thread_creation_forbidden() noexcept {
    return is_zygote.load(std::memory_order_relaxed) &&
           zygote_no_threads.load(std::memory_order_relaxed);
}
extern "C" void native_art_runtime_set_default_stack_size(size_t value) noexcept {
    default_stack_size.store(value, std::memory_order_relaxed);
}
extern "C" size_t native_art_runtime_default_stack_size() noexcept {
    return default_stack_size.load(std::memory_order_relaxed);
}
extern "C" void native_art_runtime_set_exit_hook(void (*callback)(int)) noexcept {
    exit_hook = callback;
}
extern "C" [[noreturn]] void native_art_runtime_exit(int status) noexcept {
    // Original JVM_Exit -> Runtime::CallExitHook -> FastExit. This is the native terminal
    // operation, not java.lang.Runtime.exit's start-all/join-all protocol.
    LOG(INFO) << "System.exit called, status: " << status;
    if (exit_hook != nullptr) {
        exit_hook(status);
        LOG(WARNING) << "Exit hook returned instead of exiting!";
    }
    art::FastExit(status);
}
