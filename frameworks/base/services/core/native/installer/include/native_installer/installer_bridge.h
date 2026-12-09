// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstddef>
#include <cstdint>

struct NativeInstallerBridge;

enum NativeInstallerLifecycleEvent : int32_t {
    NATIVE_INSTALLER_DISCONNECTED = 1,
    NATIVE_INSTALLER_CONNECTED = 2,
    NATIVE_INSTALLER_RETRY_REQUIRED = 3,
};

using NativeInstallerLifecycleCallback = void (*)(void* context, int32_t event);

extern "C" int32_t native_installer_create(NativeInstallerLifecycleCallback callback,
                                           void* callback_context, NativeInstallerBridge** bridge,
                                           char* error, size_t error_size);
extern "C" void native_installer_destroy(NativeInstallerBridge* bridge);
extern "C" int32_t native_installer_connect(NativeInstallerBridge* bridge, char* error,
                                            size_t error_size);
extern "C" void native_installer_stop(NativeInstallerBridge* bridge);
extern "C" int32_t native_installer_invalidate_mounts(NativeInstallerBridge* bridge, char* error,
                                                      size_t error_size);
extern "C" int32_t native_installer_is_quota_supported(NativeInstallerBridge* bridge,
                                                       const char* volume_uuid, bool* supported,
                                                       char* error, size_t error_size);
extern "C" int32_t native_installer_get_user_size(NativeInstallerBridge* bridge,
                                                  const char* volume_uuid, int32_t user_id,
                                                  int32_t flags, const int32_t* app_ids,
                                                  size_t app_id_count, int64_t* sizes,
                                                  size_t size_count, char* error,
                                                  size_t error_size);
extern "C" int32_t native_installer_set_app_quota(NativeInstallerBridge* bridge,
                                                   const char* volume_uuid, int32_t user_id,
                                                   int32_t app_id, int64_t cache_quota,
                                                   char* error, size_t error_size);
extern "C" int32_t native_installer_free_cache(NativeInstallerBridge* bridge,
                                                const char* volume_uuid,
                                                int64_t target_free_bytes, int32_t flags,
                                                char* error, size_t error_size);
