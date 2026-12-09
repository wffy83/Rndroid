/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *     http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations under it.
 */
#pragma once
#include <stddef.h>
#include <stdint.h>

// Original ART Runtime startup/post-fork state. Not a general shutdown API. The Zygote
// lifecycle owner changes these flags at its existing single-threaded entry boundaries.
extern "C" void native_art_runtime_set_zygote(bool value) noexcept;
// JNI-style native attachment is forbidden for the whole Zygote mode, not just its
// ordinary Thread.nativeCreate no-thread interval.
extern "C" bool native_art_runtime_is_zygote() noexcept;
extern "C" void native_art_runtime_set_zygote_no_thread_section(bool value) noexcept;
extern "C" bool native_art_runtime_thread_creation_forbidden() noexcept;
// Runtime startup's original StackSize option; no per-Thread replacement default.
extern "C" void native_art_runtime_set_default_stack_size(size_t value) noexcept;
extern "C" size_t native_art_runtime_default_stack_size() noexcept;
// Original startup HookExit option. Callback must not unwind; install before threads/fork.
extern "C" void native_art_runtime_set_exit_hook(void (*callback)(int)) noexcept;
extern "C" [[noreturn]] void native_art_runtime_exit(int status) noexcept;
