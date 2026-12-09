// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Called once for every idmap path written by the existing `idmap2 create-multiple` binary.
// `path` remains valid only for the callback duration.
typedef bool (*NativeOverlayConfigIdmapPathCallback)(void* context, const char* path);

// Executes the exact command shape used by OverlayConfig's zygote bootstrap:
//
//   /system/bin/idmap2 create-multiple --target-apk-path <target>
//       --overlay-apk-path <overlay>... --policy public --policy <partition-policy>
//       [--ignore-overlayable]
//
// The caller owns overlay selection/order and receives the idmap paths from stdout through
// `callback`. This bridge never searches /data/resource-cache, because the idmap2 result is the
// authoritative active list for this bootstrap transaction.
//
// Returns zero on success. On failure it writes a NUL-terminated diagnostic when possible.
int32_t native_overlay_config_create_framework_idmaps(
        const char* target_apk_path, const char* const* overlay_apk_paths,
        size_t overlay_apk_path_count, const char* const* policies, size_t policy_count,
        bool enforce_overlayable, NativeOverlayConfigIdmapPathCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
