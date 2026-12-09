// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Internal original-owner C++ reader only: manager is borrowed AssetManager2 under its lock.
// Callback must not retain the pointer or reenter AssetManager.
bool native_system_resources_with_manager(bool (*callback)(void*, void*), void* context,
                                          char* error, size_t capacity, void** owned_failure);

#ifdef __cplusplus
}
#endif
