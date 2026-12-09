// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

// Native Zygote's AssetManager construction stage, before any child fork. This is not a
// Resources preload/readiness signal. On failure the original caller logs and may retry later.
bool native_system_assets_preload(char* error_buffer, size_t error_buffer_size);

// AssetManager.getSystem's lazy construction and retained sSystemApkAssets graph. The opaque
// result is owned by the caller and released with native_framework_resources_destroy.
void* native_system_assets_acquire(char* error_buffer, size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
