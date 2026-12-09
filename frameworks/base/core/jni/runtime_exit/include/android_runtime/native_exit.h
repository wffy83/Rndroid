/* Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
#pragma once
#include <stddef.h>
// AndroidRuntime's original argv memory is supplied once before threads/fork, never copied.
extern "C" void native_android_runtime_set_argument_block(char* start, size_t length) noexcept;
extern "C" int native_android_runtime_set_arg_v0(const char* name) noexcept;
// Original AndroidRuntime instance state, not java.lang.Runtime's hook registry.
// Configure once at launcher startup, before threads/fork; null means the base empty onExit.
extern "C" void native_android_runtime_set_on_exit(void (*callback)(int)) noexcept;
// Original RuntimeInit.nativeSetExitWithoutCleanup; applicationInit must call at its own point.
extern "C" void native_android_runtime_set_exit_without_cleanup(bool value) noexcept;
extern "C" [[noreturn]] void native_android_runtime_exit(int status) noexcept;
