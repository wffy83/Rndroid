// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

// The original Resources/AssetManager owner holds its manager lock throughout
// this synchronous borrowed read. No manager, string or callback pointer escapes.
typedef void (*NativeResourceNameUnits)(void*, const uint16_t*, size_t);

#ifdef __cplusplus
extern "C" {
#endif

// 0 = actual name component supplied, 1 = original null/NotFound result,
// 2 = invalid Native borrowing arguments (not Resources.NotFound).
int32_t native_resource_manager_resource_package_name(const void* manager, uint32_t id,
        NativeResourceNameUnits receive, void* context);
int32_t native_resource_manager_resource_type_name(const void* manager, uint32_t id,
        NativeResourceNameUnits receive, void* context);
int32_t native_resource_manager_resource_entry_name(const void* manager, uint32_t id,
        NativeResourceNameUnits receive, void* context);

#ifdef __cplusplus
}
#endif
