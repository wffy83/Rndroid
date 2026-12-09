// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    NATIVE_OBB_TYPE_FILE = 1,
    NATIVE_OBB_TYPE_DIRECTORY = 2,
};

struct NativeObbRestoreMetadata {
    uint64_t operation_id;
    uint64_t size;
    int32_t file_type;
    uint64_t mode;
    uint64_t modified_time_seconds;
};

// All descriptors are borrowed and remain owned by Rust.  `root_fd` must be the canonical,
// no-symlink primary app OBB root opened by Storage/Environment.  `cancel_fd` is the readable end
// of a one-shot cancellation socket.  Zero is success; negative errno-style values are failures.
int32_t native_obb_finish_empty_backup(int32_t output_fd, int32_t cancel_fd, char* error,
                                       size_t error_size);

int32_t native_obb_backup_tree(int32_t root_fd, int32_t output_fd, const char* package_name,
                               int32_t cancel_fd, char* error, size_t error_size);

// Consumes exactly `size` bytes when Storage cannot provide a restore root.  This preserves the
// API-34 full-restore stream position while the Rust authority reports StorageUnavailable.
int32_t native_obb_discard_restore_payload(int32_t input_fd, uint64_t size, int32_t cancel_fd,
                                           char* error, size_t error_size);

int32_t native_obb_restore_file(int32_t root_fd, int32_t input_fd, const char* relative_path,
                                const struct NativeObbRestoreMetadata* metadata, int32_t cancel_fd,
                                char* error, size_t error_size);

#ifdef __cplusplus
}
#endif
