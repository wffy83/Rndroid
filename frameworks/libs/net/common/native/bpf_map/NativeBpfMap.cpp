// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * BpfMap.java's original JNI syscall body without JNI/ART. The Rust sFdCache owner is statically
 * linked once into this same shared image; consumers never open or close independent Java-map FDs.
 */
#include <errno.h>
#include <unistd.h>

#define BPF_FD_JUST_USE_INT
#include "BpfSyscallWrappers.h"
#include "bpf/KernelUtils.h"

extern "C" int native_bpf_map_sys_fd_get(const char* path, int mode, int key_size,
                                          int value_size, int* output, int* failed_operation) {
    if (path == nullptr || output == nullptr || failed_operation == nullptr) return EFAULT;
    *failed_operation = 0;
    const int fd = android::bpf::bpfFdGet(path, static_cast<unsigned>(mode));
    if (fd < 0) return errno;
    if (android::bpf::isAtLeastKernelVersion(4, 14, 0)) {
        if (android::bpf::bpfGetFdKeySize(fd) != key_size) {
            close(fd);
            *failed_operation = 1;
            return EBADFD;
        }
        if (android::bpf::bpfGetFdValueSize(fd) != value_size) {
            close(fd);
            *failed_operation = 2;
            return EBADFD;
        }
    }
    *output = fd;
    return 0;
}

extern "C" int native_bpf_map_write(int fd, const void* key, const void* value, int flags) {
    return android::bpf::writeToMapEntry(fd, key, value, flags) == 0 ? 0 : errno;
}

extern "C" int native_bpf_map_delete(int fd, const void* key) {
    return android::bpf::deleteMapEntry(fd, key) == 0 ? 0 : errno;
}

extern "C" int native_bpf_map_find(int fd, const void* key, void* value) {
    return android::bpf::findMapEntry(fd, key, value) == 0 ? 0 : errno;
}

extern "C" int native_bpf_map_next(int fd, const void* key, void* next_key) {
    return android::bpf::getNextMapKey(fd, key, next_key) == 0 ? 0 : errno;
}
