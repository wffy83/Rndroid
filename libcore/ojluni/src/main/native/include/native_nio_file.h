// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original FileDispatcherImpl/FileChannelImpl native operations, without JNI/VM objects.
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// IOStatus values are retained: -3 interrupted, -4 thrown with errno in error.
int64_t native_file_dispatcher_size(int fd, int* error);
int64_t native_file_channel_position(int fd, int64_t offset, int* error);
int64_t native_file_channel_page_size(void);
// kind: 0 mapped, 1 IOException, 2 OutOfMemory, 3 original INTERRUPTED sentinel.
// No policy or retry here: map's initial attempt and ENOMEM retry have different policy rules.
int64_t native_file_channel_map_readonly(int fd, int64_t offset, int64_t length,
                                       int* kind, int* error);
int native_file_channel_unmap(int64_t address, int64_t length, int* error);
#ifdef __cplusplus
}
#endif
