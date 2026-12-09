// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstddef>
#include <cstdint>

extern "C" {

enum NativeCompatCallStatus : int32_t {
    NATIVE_COMPAT_OK = 0,
    NATIVE_COMPAT_SECURITY = 1,
    NATIVE_COMPAT_ILLEGAL_ARGUMENT = 2,
    NATIVE_COMPAT_FAILED = 3,
};

enum NativeCompatMemtagPropertyValue : int32_t {
    NATIVE_COMPAT_MEMTAG_PROPERTY_INVALID = -1,
    NATIVE_COMPAT_MEMTAG_PROPERTY_OTHER = 0,
    NATIVE_COMPAT_MEMTAG_PROPERTY_SYNC = 1,
    NATIVE_COMPAT_MEMTAG_PROPERTY_ASYNC = 2,
    NATIVE_COMPAT_MEMTAG_PROPERTY_OFF = 3,
};

struct NativePlatformCompatCallbacks {
    const void* context;
    void (*drop_context)(const void* context);
    int32_t (*report_change_by_package)(const void* context, int64_t change_id,
                                        const char* package_name, int32_t user_id, char* error,
                                        size_t error_capacity);
    int32_t (*report_change_by_uid)(const void* context, int64_t change_id, int32_t uid,
                                    char* error, size_t error_capacity);
    int32_t (*is_change_enabled_by_package)(const void* context, int64_t change_id,
                                            const char* package_name, int32_t user_id,
                                            bool* enabled, char* error, size_t error_capacity);
    int32_t (*is_change_enabled_by_uid)(const void* context, int64_t change_id, int32_t uid,
                                        bool* enabled, char* error, size_t error_capacity);
};

void* native_platform_compat_service_create(const NativePlatformCompatCallbacks* callbacks);
void native_platform_compat_service_destroy(void* service);
int32_t native_platform_compat_service_publish(void* service, char* error, size_t error_capacity);

void native_platform_compat_write_report(int32_t uid, int64_t change_id, int32_t state,
                                         int32_t source);
bool native_platform_compat_is_debuggable_build();
bool native_platform_compat_is_final_build();
int32_t native_platform_compat_platform_target_sdk();
int32_t native_platform_compat_memtag_app_override(const char* package_name);
int32_t native_platform_compat_memtag_app_default();
int32_t native_platform_compat_memtag_default();
bool native_platform_compat_supports_memory_tagging();
bool native_platform_compat_supports_tagged_pointers();

} // extern "C"
