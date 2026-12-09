/*
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */

// android.util.MemoryIntArray's original ashmem owner, without JNI. The mapping,
// protection downgrade, size-race check, pinning and relaxed atomics follow
// core/jni/android_util_MemoryIntArray.cpp. Consumers share this loaded DSO.
#include <atomic>
#include <cerrno>
#include <cstdint>
#include <mutex>
#include <new>
#include <cutils/ashmem.h>
#if defined(__BIONIC__)
#include <linux/ashmem.h>
#else
// libcutils' original ashmem-host simulator uses these Linux ashmem UAPI
// return values. Host builds are not evidence of device protection/purging.
constexpr int ASHMEM_WAS_PURGED = 1;
constexpr int ASHMEM_IS_UNPINNED = 0;
#endif
#include <sys/mman.h>
#include <unistd.h>

namespace {
// Stable C error values; the Rust facade retains exception category and errno.
enum Error : int32_t {
    OK = 0, BAD_NAME = 1, BAD_SIZE = 2, CREATE_FAILED = 3,
    PROTECTION_FAILED = 4, BAD_FD = 5, SYSTEM_IO = 6, BAD_ASHMEM_SIZE = 7,
    MAP_FAILED_ERROR = 8, UNMAP_FAILED = 9, UNPIN_FAILED = 10, PURGED = 11,
    TOO_LARGE = 12, CLOSED = 13, READ_ONLY = 14, BAD_INDEX = 15,
};

struct Array {
    std::atomic_uint references{1};
    // Native references are shareable; serialize close against a live operation.
    // Settings' own cache/registry locks still define its original ordering.
    std::mutex mutex;
    int fd = -1;
    void* address = nullptr;
    size_t mappedSize = 0;
    bool owner = false;

    ~Array() {
        if (address != nullptr) munmap(address, mappedSize);
        if (fd >= 0) close(fd);
    }
};

int32_t sizeLocked(Array* array, int32_t* size, int32_t* savedErrno) {
    if (array->fd < 0) return CLOSED;
    if (!ashmem_valid(array->fd)) {
        *savedErrno = errno;
        return SYSTEM_IO;
    }
    const int bytes = ashmem_get_size_region(array->fd);
    if (bytes < 0) {
        *savedErrno = errno;
        return SYSTEM_IO;
    }
    *size = bytes / sizeof(std::atomic_int);
    return OK;
}

int32_t closeLocked(Array* array, int32_t* savedErrno) {
    if (array->fd < 0) return OK;
    if (!ashmem_valid(array->fd)) {
        *savedErrno = errno;
        return SYSTEM_IO;
    }
    const int bytes = ashmem_get_size_region(array->fd);
    if (bytes <= 0) return BAD_ASHMEM_SIZE;
    if (array->address != nullptr) {
        if (munmap(array->address, bytes) < 0) return UNMAP_FAILED;
        array->address = nullptr;
    }
    if (array->owner && ashmem_unpin_region(array->fd, 0, 0) != ASHMEM_IS_UNPINNED) {
        return UNPIN_FAILED;
    }
    close(array->fd);
    array->fd = -1;
    return OK;
}

int32_t openOwnedFd(int fd, bool owner, Array** output, int32_t* savedErrno) {
    // This function consumes fd on every path, including failed construction.
    auto* array = new Array;
    array->fd = fd;
    array->owner = owner;
    int32_t result = OK;
    if (fd < 0) {
        result = BAD_FD;
    } else if (!ashmem_valid(fd)) {
        *savedErrno = errno;
        result = SYSTEM_IO;
    } else {
        const int bytes = ashmem_get_size_region(fd);
        if (bytes <= 0) {
            result = BAD_ASHMEM_SIZE;
        } else {
            void* address = mmap(nullptr, bytes, owner ? PROT_READ | PROT_WRITE : PROT_READ,
                                 MAP_SHARED, fd, 0);
            if (address == MAP_FAILED) {
                result = MAP_FAILED_ERROR;
            } else {
                array->address = address;
                array->mappedSize = bytes;
                // The first mmap fixes the ashmem size. Never trust the pre-mmap
                // size for access/unmapping before validating it again.
                if (ashmem_get_size_region(fd) != bytes) {
                    result = BAD_FD;
                } else if (owner) {
                    new (address) std::atomic_int[bytes / sizeof(std::atomic_int)];
                    if (ashmem_set_prot_region(fd, PROT_READ) < 0) {
                        result = PROTECTION_FAILED;
                    }
                }
            }
        }
    }
    if (result != OK) {
        delete array;
        return result;
    }
    *output = array;
    return OK;
}
}  // namespace

extern "C" {
int32_t native_memory_int_array_create(const char* name, int32_t size, void** output,
                                       int32_t* savedErrno) {
    *output = nullptr;
    if (size > 1024) return TOO_LARGE;
    if (name == nullptr) return BAD_NAME;
    if (size <= 0) return BAD_SIZE;
    const int fd = ashmem_create_region(name, sizeof(std::atomic_int) * size);
    if (fd < 0) return CREATE_FAILED;
    if (ashmem_set_prot_region(fd, PROT_READ | PROT_WRITE) < 0) {
        close(fd);
        return PROTECTION_FAILED;
    }
    Array* array = nullptr;
    const auto result = openOwnedFd(fd, true, &array, savedErrno);
    *output = array;
    return result;
}

int32_t native_memory_int_array_import(int32_t ownedFd, void** output, int32_t* savedErrno) {
    Array* array = nullptr;
    const auto result = openOwnedFd(ownedFd, false, &array, savedErrno);
    *output = array;
    return result;
}

void native_memory_int_array_retain(void* handle) {
    static_cast<Array*>(handle)->references.fetch_add(1, std::memory_order_relaxed);
}

void native_memory_int_array_release(void* handle) {
    auto* array = static_cast<Array*>(handle);
    if (array->references.fetch_sub(1, std::memory_order_acq_rel) == 1) {
        int32_t ignored = 0;
        closeLocked(array, &ignored);
        // Failed explicit/final close must not leak the remaining fd/mapping.
        delete array;
    }
}

int32_t native_memory_int_array_close(void* handle, int32_t* savedErrno) {
    auto* array = static_cast<Array*>(handle);
    std::lock_guard lock(array->mutex);
    return closeLocked(array, savedErrno);
}

int32_t native_memory_int_array_size(void* handle, int32_t* size, int32_t* savedErrno) {
    auto* array = static_cast<Array*>(handle);
    std::lock_guard lock(array->mutex);
    return sizeLocked(array, size, savedErrno);
}

int32_t native_memory_int_array_access(void* handle, int32_t index, int32_t write,
                                      int32_t* value, int32_t* savedErrno) {
    auto* array = static_cast<Array*>(handle);
    std::lock_guard lock(array->mutex);
    if (array->fd < 0) return CLOSED;
    if (write && !array->owner) return READ_ONLY;
    int32_t size = 0;
    const auto result = sizeLocked(array, &size, savedErrno);
    if (result != OK) return result;
    if (index < 0 || index >= size) {
        *value = size - 1;
        return BAD_INDEX;
    }
    if (!ashmem_valid(array->fd)) {
        *savedErrno = errno;
        return SYSTEM_IO;
    }
    if (ashmem_pin_region(array->fd, 0, 0) == ASHMEM_WAS_PURGED) return PURGED;
    // Only a failed explicit close can have unmapped without closing the fd.
    // Never dereference that mapping on a subsequent operation.
    if (array->address == nullptr) return BAD_FD;
    auto* slot = static_cast<std::atomic_int*>(array->address) + index;
    if (write) slot->store(*value, std::memory_order_relaxed);
    else *value = slot->load(std::memory_order_relaxed);
    return OK;
}

int32_t native_memory_int_array_fd(void* handle, int32_t* fd, int32_t* savedErrno) {
    auto* array = static_cast<Array*>(handle);
    std::lock_guard lock(array->mutex);
    // ParcelFileDescriptor.fromFd duplicates; never transfer the owner's fd.
    *fd = dup(array->fd);
    if (*fd < 0) {
        *savedErrno = errno;
        return SYSTEM_IO;
    }
    return OK;
}

int32_t native_memory_int_array_state(void* handle, int32_t* fd, int32_t* writable) {
    auto* array = static_cast<Array*>(handle);
    std::lock_guard lock(array->mutex);
    *fd = array->fd;
    *writable = array->owner;
    return OK;
}
}  // extern "C"
