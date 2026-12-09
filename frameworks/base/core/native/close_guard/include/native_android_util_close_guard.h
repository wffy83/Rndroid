// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#ifndef NATIVE_ANDROID_UTIL_CLOSE_GUARD_H
#define NATIVE_ANDROID_UTIL_CLOSE_GUARD_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Owned diagnostic guard. Release does not warn or close the protected resource.
const void* native_android_util_close_guard_create(void);
void native_android_util_close_guard_retain(const void* guard);
void native_android_util_close_guard_release(const void* guard);
// Null error means success. Non-null transfers the original shared Handler failure handle.
void* native_android_util_close_guard_open(const void* guard, const uint16_t* method,
                                         size_t length, bool present);
void* native_android_util_close_guard_close(const void* guard);
void* native_android_util_close_guard_warn_if_open(const void* guard);
#ifdef __cplusplus
}
#endif
#endif
