// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_permission/persistence_bridge.h"

#include <linux/fsverity.h>
#include <sys/ioctl.h>

#include <cerrno>
#include <cstdint>

extern "C" int32_t native_permission_enable_fsverity(int fd) {
    if (fd < 0) {
        return EINVAL;
    }

    fsverity_enable_arg argument = {};
    argument.version = 1;
    argument.hash_algorithm = FS_VERITY_HASH_ALG_SHA256;
    argument.block_size = 4096;
    argument.salt_size = 0;
    argument.salt_ptr = reinterpret_cast<uintptr_t>(nullptr);
    if (ioctl(fd, FS_IOC_ENABLE_VERITY, &argument) < 0) {
        return errno;
    }
    return 0;
}
