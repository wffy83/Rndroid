/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include <stddef.h>
#include <stdint.h>
struct NativeSystemPropertyInitResult {
    int32_t code;
    int32_t error_number;
    size_t index;
};
struct NativeSystemPropertyStartupResult {
    int32_t phase;
    NativeSystemPropertyInitResult result;
};
// Android locale input from the original launcher owner; no classpath/VM version prerequisite.
// Remaining retained configuration and streams still need their actual consumer validation.
extern "C" NativeSystemPropertyStartupResult native_system_initialize_android_properties(const char* locale);
