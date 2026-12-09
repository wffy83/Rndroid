/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#if !defined(__ANDROID__)
#error "PackageInstaller SELinux stage context is device-only"
#endif

#include "native_selinux/stage_context.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <selinux/android.h>
#include <selinux/label.h>
#include <selinux/selinux.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include <atomic>
#include <new>

struct NativeSelinuxStageContext {
    bool enabled;
    std::atomic<struct selabel_handle*> file_contexts{nullptr};
};

namespace {

enum class ExpectedObjectType {
    kDirectory,
    kRegularFile,
};

class ScopedFd final {
public:
    explicit ScopedFd(int fd) : fd_(fd) {}
    ~ScopedFd() {
        if (fd_ >= 0) close(fd_);
    }

    ScopedFd(const ScopedFd&) = delete;
    ScopedFd& operator=(const ScopedFd&) = delete;

    int get() const { return fd_; }
    int release() {
        const int fd = fd_;
        fd_ = -1;
        return fd;
    }

private:
    int fd_;
};

int SavedErrnoOrIo(int saved_errno) {
    return saved_errno > 0 ? saved_errno : EIO;
}

int32_t NegativeErrno(int saved_errno) {
    return -SavedErrnoOrIo(saved_errno);
}

int32_t IdentityPathFailure(int saved_errno) {
    if (saved_errno == ENOENT || saved_errno == ENOTDIR || saved_errno == ELOOP) return -ESTALE;
    return NegativeErrno(saved_errno);
}

void ResetResult(NativeSelinuxStageContextResult* result) {
    *result = {};
}

int32_t Finish(NativeSelinuxStageContextResult* result, int32_t status) {
    result->final_status = status;
    return status;
}

int DuplicateFd(int fd) {
    int duplicate;
    do {
        duplicate = fcntl(fd, F_DUPFD_CLOEXEC, 0);
    } while (duplicate < 0 && errno == EINTR);
    return duplicate;
}

int GetFileStatusFlags(int fd) {
    int flags;
    do {
        flags = fcntl(fd, F_GETFL);
    } while (flags < 0 && errno == EINTR);
    return flags;
}

int StatFd(int fd, struct stat* metadata) {
    int status;
    do {
        status = fstat(fd, metadata);
    } while (status != 0 && errno == EINTR);
    return status;
}

int StatPathWithoutFollowing(const char* path, struct stat* metadata) {
    int status;
    do {
        status = lstat(path, metadata);
    } while (status != 0 && errno == EINTR);
    return status;
}

bool HasExpectedType(mode_t mode, ExpectedObjectType expected_type) {
    switch (expected_type) {
        case ExpectedObjectType::kDirectory:
            return S_ISDIR(mode);
        case ExpectedObjectType::kRegularFile:
            return S_ISREG(mode);
    }
    return false;
}

bool HasExpectedIdentity(const struct stat& metadata, uint64_t expected_device,
                         uint64_t expected_inode) {
    return static_cast<uint64_t>(metadata.st_dev) == expected_device &&
            static_cast<uint64_t>(metadata.st_ino) == expected_inode;
}

int32_t VerifyCanonicalPath(const char* canonical_path, bool post_operation) {
    if (canonical_path == nullptr || canonical_path[0] != '/') return -EINVAL;
    if (strnlen(canonical_path, PATH_MAX) == PATH_MAX) return -ENAMETOOLONG;

    char resolved_path[PATH_MAX] = {};
    if (realpath(canonical_path, resolved_path) == nullptr) {
        return post_operation ? -ESTALE : IdentityPathFailure(errno);
    }
    if (strcmp(canonical_path, resolved_path) != 0) {
        return post_operation ? -ESTALE : -EINVAL;
    }
    return 0;
}

int32_t VerifyIdentity(int fd, const char* canonical_path, uint64_t expected_device,
                       uint64_t expected_inode, ExpectedObjectType expected_type,
                       bool post_operation) {
    const int32_t canonical_status = VerifyCanonicalPath(canonical_path, post_operation);
    if (canonical_status != 0) return canonical_status;

    struct stat fd_metadata {};
    if (StatFd(fd, &fd_metadata) != 0) {
        return post_operation ? -ESTALE : NegativeErrno(errno);
    }
    if (!HasExpectedType(fd_metadata.st_mode, expected_type) ||
        !HasExpectedIdentity(fd_metadata, expected_device, expected_inode)) {
        return -ESTALE;
    }

    struct stat path_metadata {};
    if (StatPathWithoutFollowing(canonical_path, &path_metadata) != 0) {
        return post_operation ? -ESTALE : IdentityPathFailure(errno);
    }
    if (!HasExpectedType(path_metadata.st_mode, expected_type) ||
        !HasExpectedIdentity(path_metadata, expected_device, expected_inode) ||
        path_metadata.st_dev != fd_metadata.st_dev || path_metadata.st_ino != fd_metadata.st_ino) {
        return -ESTALE;
    }
    return 0;
}

int32_t OpenVerifiedObject(const char* canonical_path, int object_fd, uint64_t expected_device,
                           uint64_t expected_inode, ExpectedObjectType expected_type,
                           int* verified_fd) {
    if (object_fd < 0 || expected_device == 0 || expected_inode == 0 || verified_fd == nullptr) {
        return -EINVAL;
    }

    const int duplicate = DuplicateFd(object_fd);
    if (duplicate < 0) return NegativeErrno(errno);
    ScopedFd candidate(duplicate);

    const int flags = GetFileStatusFlags(candidate.get());
    if (flags < 0) {
        return NegativeErrno(errno);
    }
#if defined(O_PATH)
    if ((flags & O_PATH) == O_PATH) {
        return -EBADF;
    }
#endif

    const int32_t identity_status = VerifyIdentity(candidate.get(), canonical_path, expected_device,
                                                   expected_inode, expected_type, false);
    if (identity_status != 0) return identity_status;
    *verified_fd = candidate.release();
    return 0;
}

int32_t VerifyAfterOperation(const ScopedFd& verified_fd, const char* canonical_path,
                             uint64_t expected_device, uint64_t expected_inode,
                             ExpectedObjectType expected_type,
                             NativeSelinuxStageContextResult* result) {
    const int32_t status = VerifyIdentity(verified_fd.get(), canonical_path, expected_device,
                                          expected_inode, expected_type, true);
    result->identity_status = status;
    return status;
}

int32_t RestoreconOnce(const char* canonical_path, NativeSelinuxStageContextResult* result) {
    errno = 0;
    const int restorecon_status = selinux_android_restorecon(canonical_path, 0);
    const int saved_errno = errno;
    if (restorecon_status == 0) {
        result->initial_restorecon_status = 0;
        result->initial_restorecon_errno = 0;
        return 0;
    }
    const int failure_errno = SavedErrnoOrIo(saved_errno);
    result->initial_restorecon_status = -failure_errno;
    result->initial_restorecon_errno = failure_errno;
    return -failure_errno;
}

struct selabel_handle* GetFileContextHandle(NativeSelinuxStageContext* context) {
    struct selabel_handle* handle = context->file_contexts.load(std::memory_order_acquire);
    if (handle != nullptr) return handle;

    struct selabel_handle* created = selinux_android_file_context_handle();
    if (created == nullptr) return nullptr;
    struct selabel_handle* expected = nullptr;
    if (!context->file_contexts.compare_exchange_strong(expected, created,
                                                        std::memory_order_release,
                                                        std::memory_order_acquire)) {
        selabel_close(created);
        return expected;
    }
    return created;
}

int32_t RetryStageDirectory(NativeSelinuxStageContext* context, const char* canonical_path,
                            NativeSelinuxStageContextResult* result) {
    result->retry_attempted = 1;
    errno = 0;
    struct selabel_handle* file_contexts = GetFileContextHandle(context);
    if (file_contexts == nullptr) {
        const int failure_errno = SavedErrnoOrIo(errno);
        result->retry_status = -failure_errno;
        result->retry_errno = failure_errno;
        return -failure_errno;
    }

    char* file_context = nullptr;
    errno = 0;
    if (selabel_lookup(file_contexts, &file_context, canonical_path, S_IFREG) != 0) {
        const int failure_errno = SavedErrnoOrIo(errno);
        result->retry_status = -failure_errno;
        result->retry_errno = failure_errno;
        return -failure_errno;
    }

    errno = 0;
    const int set_status = setfilecon(canonical_path, file_context);
    const int saved_errno = errno;
    freecon(file_context);
    if (set_status == 0) {
        result->retry_status = 0;
        result->retry_errno = 0;
        return 0;
    }
    const int failure_errno = SavedErrnoOrIo(saved_errno);
    result->retry_status = -failure_errno;
    result->retry_errno = failure_errno;
    return -failure_errno;
}

int32_t RestoreconWithIdentity(NativeSelinuxStageContext* context, const char* canonical_path,
                               int object_fd, uint64_t expected_device, uint64_t expected_inode,
                               ExpectedObjectType expected_type, bool retry_directory,
                               NativeSelinuxStageContextResult* result) {
    if (result == nullptr) return -EINVAL;
    ResetResult(result);
    if (context == nullptr) return Finish(result, -EINVAL);

    int opened_fd = -1;
    const int32_t open_status = OpenVerifiedObject(canonical_path, object_fd, expected_device,
                                                   expected_inode, expected_type, &opened_fd);
    if (open_status != 0) {
        result->identity_status = open_status;
        return Finish(result, open_status);
    }
    ScopedFd stable_fd(opened_fd);

    if (!context->enabled) return Finish(result, 0);

    const int32_t initial_status = RestoreconOnce(canonical_path, result);
    const int32_t after_initial = VerifyAfterOperation(stable_fd, canonical_path, expected_device,
                                                       expected_inode, expected_type, result);
    if (after_initial != 0) return Finish(result, after_initial);
    if (initial_status == 0 || !retry_directory) return Finish(result, initial_status);

    const int32_t retry_status = RetryStageDirectory(context, canonical_path, result);
    const int32_t after_retry = VerifyAfterOperation(stable_fd, canonical_path, expected_device,
                                                     expected_inode, expected_type, result);
    if (after_retry != 0) return Finish(result, after_retry);
    return Finish(result, retry_status);
}

} // namespace

extern "C" int32_t native_selinux_stage_context_create(NativeSelinuxStageContext** context) {
    if (context == nullptr) return -EINVAL;
    *context = nullptr;

    NativeSelinuxStageContext* created = new (std::nothrow) NativeSelinuxStageContext;
    if (created == nullptr) return -ENOMEM;
    created->enabled = is_selinux_enabled() == 1;
    *context = created;
    return 0;
}

extern "C" void native_selinux_stage_context_destroy(NativeSelinuxStageContext* context) {
    if (context == nullptr) return;
    struct selabel_handle* file_contexts = context->file_contexts.load(std::memory_order_acquire);
    if (file_contexts != nullptr) selabel_close(file_contexts);
    delete context;
}

extern "C" int32_t native_selinux_restorecon_stage_directory(
        NativeSelinuxStageContext* context, const char* canonical_path, int32_t object_fd,
        uint64_t expected_device, uint64_t expected_inode,
        NativeSelinuxStageContextResult* result) {
    return RestoreconWithIdentity(context, canonical_path, object_fd, expected_device,
                                  expected_inode, ExpectedObjectType::kDirectory, true, result);
}

extern "C" int32_t native_selinux_restorecon_hardlinked_stage_file(
        NativeSelinuxStageContext* context, const char* canonical_path, int32_t object_fd,
        uint64_t expected_device, uint64_t expected_inode,
        NativeSelinuxStageContextResult* result) {
    return RestoreconWithIdentity(context, canonical_path, object_fd, expected_device,
                                  expected_inode, ExpectedObjectType::kRegularFile, false, result);
}
