// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Narrow C ABI over Android 14's existing C++ IInstalld client. A null volume UUID means the
// internal private volume. Every function returns zero on success and writes a NUL-terminated
// diagnostic when the supplied error buffer is non-empty.
int32_t native_package_installd_ping(char* error_message, size_t error_message_size);
int32_t native_package_installd_set_first_boot(char* error_message, size_t error_message_size);
int32_t native_package_installd_migrate_legacy_obb_data(char* error_message,
                                                        size_t error_message_size);
int32_t native_package_installd_fixup_app_data(int32_t flags, char* error_message,
                                               size_t error_message_size);
// For every call below that takes binder_exception, it is a required live output pointer:
// 1 only after an actual Binder Exception, 2 for transport NO_MEMORY/OutOfMemoryError,
// 0 for success or Native lookup/argument failures. Diagnostic/numeric codes are not class facts.
int32_t native_package_installd_try_mount_data_mirror(const char* volume_uuid,
                                                       int32_t* binder_exception,
                                                       char* error_message,
                                                       size_t error_message_size);
int32_t native_package_installd_cleanup_invalid_package_dirs(const char* volume_uuid,
                                                             int32_t user_id, int32_t flags,
                                                             int32_t* binder_exception,
                                                             char* error_message,
                                                             size_t error_message_size);
int32_t native_package_installd_migrate_app_data(const char* volume_uuid, const char* package_name,
                                                 int32_t user_id, int32_t storage_flag,
                                                 int32_t* binder_exception,
                                                 char* error_message, size_t error_message_size);
int32_t native_package_installd_create_user_data(const char* volume_uuid, int32_t user_id,
                                                 int32_t user_serial, int32_t flags,
                                                 int32_t* binder_exception,
                                                 char* error_message, size_t error_message_size);
int32_t native_package_installd_destroy_user_data(const char* volume_uuid, int32_t user_id,
                                                  int32_t flags, int32_t* binder_exception,
                                                  char* error_message,
                                                  size_t error_message_size);

int32_t native_package_create_app_data(const char* volume_uuid, const char* package_name,
                                       int32_t user_id, int32_t flags, int32_t app_id,
                                       int32_t previous_app_id, const char* seinfo,
                                       int32_t target_sdk_version, int64_t* ce_data_inode,
                                       int32_t* binder_exception,
                                       char* error_message, size_t error_message_size);

// API-34 Installer.Batch's one createAppDataBatched IPC (the caller slices at 256 entries).
// The callbacks borrow message bytes only until they return; no C++ string crosses ownership.
struct NativePackageCreateAppDataBatchArg {
    const char* volume_uuid;
    const char* package_name;
    int32_t user_id;
    int32_t flags;
    int32_t app_id;
    const char* seinfo;
    int32_t target_sdk_version;
};
typedef void (*NativePackageCreateAppDataBatchResult)(void* context, size_t index,
                                                      int64_t ce_data_inode,
                                                      int32_t exception_code,
                                                      const char* message, size_t message_size);
typedef void (*NativePackageCreateAppDataBatchFailure)(void* context,
                                                       int32_t binder_exception_code,
                                                       int32_t service_specific_code,
                                                       int32_t transaction_error,
                                                       const char* message, size_t message_size);
int32_t native_package_create_app_data_batched(
        const struct NativePackageCreateAppDataBatchArg* args, size_t count,
        void* context, NativePackageCreateAppDataBatchResult result,
        NativePackageCreateAppDataBatchFailure failure);

int32_t native_package_destroy_app_data(const char* volume_uuid, const char* package_name,
                                        int32_t user_id, int32_t flags, int64_t ce_data_inode,
                                        int32_t* binder_exception,
                                        char* error_message, size_t error_message_size);

int32_t native_package_destroy_app_profiles(const char* package_name, char* error_message,
                                            size_t error_message_size);

int32_t native_package_remove_package_dir(const char* package_name, const char* package_dir,
                                          char* error_message, size_t error_message_size);

int32_t native_package_link_native_library_directory(const char* volume_uuid,
                                                     const char* package_name,
                                                     const char* native_library_path_32,
                                                     int32_t user_id, int32_t* binder_exception,
                                                     char* error_message,
                                                     size_t error_message_size);

#ifdef __cplusplus
}
#endif
