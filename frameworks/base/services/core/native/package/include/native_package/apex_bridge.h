// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*NativePackageApexInfoCallback)(void* context, const char* module_name,
                                              const char* module_path, int64_t version_code,
                                              const char* version_name,
                                              uint8_t has_class_path_jars);

typedef void (*NativePackageActiveApexCallback)(void* context, const char* module_name,
                                                const char* module_path,
                                                const char* preinstalled_module_path,
                                                uint8_t is_factory, uint8_t active_apex_changed);

typedef void (*NativePackageApexContainerCallback)(void* context, const char* module_name,
                                                   const char* module_path, uint8_t is_factory,
                                                   uint8_t is_active);

// Narrow bridge to the mature C++ backend generated for apexd's existing platform AIDL.
// String pointers are valid only for the duration of the callback and must be copied by Rust.
int32_t native_package_get_staged_apex_infos(int32_t session_id, const int32_t* child_session_ids,
                                             size_t child_session_count, void* context,
                                             NativePackageApexInfoCallback callback,
                                             char* error_message, size_t error_message_size);

// Returns the active APEX mount inputs used by Android's boot package scanner.
int32_t native_package_get_active_apex_infos(void* context,
                                             NativePackageActiveApexCallback callback,
                                             char* error_message, size_t error_message_size);

// Returns every APEX container apexd exposes to Package's boot scan. Package parses each
// container manifest exactly once to obtain the Android packageName -> apexModuleName mapping;
// callers must not infer the package name from a module name or mounted path.
int32_t native_package_get_all_apex_container_infos(void* context,
                                                    NativePackageApexContainerCallback callback,
                                                    char* error_message, size_t error_message_size);

#ifdef __cplusplus
}
#endif
