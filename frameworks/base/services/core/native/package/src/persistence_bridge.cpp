// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_package/persistence_bridge.h"

#include <linux/fsverity.h>
#include <selinux/android.h>
#include <selinux/label.h>
#include <selinux/selinux.h>
#include <sys/stat.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include <cerrno>
#include <cstdint>

#include <private/android_filesystem_config.h>

extern "C" int native_package_enable_fsverity(int fd) {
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

extern "C" int native_package_restorecon_recursive(const char* path) {
    if (path == nullptr || path[0] == '\0') {
        return EINVAL;
    }
    if (selinux_android_restorecon(path, SELINUX_ANDROID_RESTORECON_RECURSE) < 0) {
        return errno;
    }
    return 0;
}
