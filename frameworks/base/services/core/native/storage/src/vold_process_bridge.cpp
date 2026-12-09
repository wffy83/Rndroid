// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_storage/vold_process_bridge.h"

#include <android-base/properties.h>
#include <android-base/stringprintf.h>
#include <android/binder_libbinder.h>
#include <android/os/BnVoldListener.h>
#include <android/os/IVoldMountCallback.h>
#include <android/os/CreateAppDataArgs.h>
#include <android/os/CreateAppDataResult.h>
#include <android/os/IInstalld.h>
#include <android/os/IStoraged.h>
#include <android/os/IVold.h>
#include <arpa/inet.h>
#include <binder/IBinder.h>
#include <binder/IServiceManager.h>
#include <binder/Status.h>
#include <binder/Parcel.h>
#include <dirent.h>
#include <fcntl.h>
#include <incfs_ndk.h>
#include <linux/fsverity.h>
#include <linux/incrementalfs.h>
#include <pthread.h>
#include <sys/ioctl.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/xattr.h>
#include <unistd.h>
#include <utils/RefBase.h>
#include <utils/String16.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cerrno>
#include <climits>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <new>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

using android::defaultServiceManager;
using android::IBinder;
using android::interface_cast;
using android::IServiceManager;
using android::sp;
using android::String16;
using android::wp;
using android::base::StringPrintf;
using android::binder::Status;
using android::os::BnVoldListener;
using android::os::IInstalld;
using android::os::IStoraged;
using android::os::IVold;
using android::os::IVoldListener;

void SetError(char* error, size_t error_size, const std::string& message) {
    if (error == nullptr || error_size == 0) return;
    std::snprintf(error, error_size, "%s", message.c_str());
}

sp<IVold> GetVold(char* error, size_t error_size) {
    const auto service_manager = defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error, error_size, "default Binder service manager is unavailable");
        return nullptr;
    }
    const auto binder = service_manager->checkService(String16("vold"));
    if (binder == nullptr) {
        SetError(error, error_size, "vold Binder service is unavailable");
        return nullptr;
    }
    const auto vold = interface_cast<IVold>(binder);
    if (vold == nullptr) SetError(error, error_size, "vold Binder has the wrong interface");
    return vold;
}

sp<IInstalld> GetInstalld(char* error, size_t error_size) {
    const auto service_manager = defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error, error_size, "default Binder service manager is unavailable");
        return nullptr;
    }
    const auto binder = service_manager->checkService(String16("installd"));
    if (binder == nullptr) {
        SetError(error, error_size, "installd Binder service is unavailable");
        return nullptr;
    }
    const auto installd = interface_cast<IInstalld>(binder);
    if (installd == nullptr) SetError(error, error_size, "installd Binder has the wrong interface");
    return installd;
}

int32_t TranslateStatus(const Status& status, char* error, size_t error_size) {
    if (status.isOk()) return 0;
    SetError(error, error_size, status.toString8().c_str());
    const int32_t transaction = status.transactionError();
    if (transaction != 0) return transaction;
    const int32_t service_specific = status.serviceSpecificErrorCode();
    return service_specific != 0 ? -service_specific : -EIO;
}

bool ValidPackageName(const char* package_name) {
    if (package_name == nullptr || package_name[0] == '\0') return false;
    const std::string_view name(package_name);
    return name != "." && name != ".." && name.find('/') == std::string_view::npos &&
            name.find('\\') == std::string_view::npos;
}

bool ValidRequiredString(const char* value) {
    return value != nullptr && value[0] != '\0';
}

std::optional<std::string> OptionalString(const char* value) {
    return value == nullptr ? std::nullopt : std::make_optional<std::string>(value);
}

bool ValidExtFilename(const char* name) {
    if (name == nullptr || name[0] == '\0') return false;
    const std::string_view value(name);
    return value.size() <= 255 && value != "." && value != ".." &&
            value.find('/') == std::string_view::npos;
}

constexpr size_t kApplicationBindSelinuxLabelCapacity = 256;

int32_t ErrnoStatus(const char* operation, char* error, size_t error_size);

struct NativeStorageApplicationBindPathMetadata {
    uint64_t device;
    uint64_t inode;
    uint32_t uid;
    uint32_t gid;
    uint32_t mode;
    char selinux_label[kApplicationBindSelinuxLabelCapacity];
};

int32_t VerifyApplicationBindPath(const char* path, uint32_t expected_uid, uint64_t expected_inode,
                                  NativeStorageApplicationBindPathMetadata* metadata, char* error,
                                  size_t error_size) {
    if (path == nullptr || path[0] != '/' || metadata == nullptr) {
        SetError(error, error_size, "invalid application app-data path verification request");
        return -EINVAL;
    }

    char canonical[PATH_MAX] = {};
    if (realpath(path, canonical) == nullptr) {
        return ErrnoStatus("realpath application app-data directory", error, error_size);
    }
    if (std::strcmp(path, canonical) != 0) {
        SetError(error, error_size, "application app-data directory is not canonical");
        return -EINVAL;
    }

    const int directory_fd =
            TEMP_FAILURE_RETRY(open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (directory_fd < 0) {
        return ErrnoStatus("open application app-data directory", error, error_size);
    }
    struct stat stat_buffer {};
    if (TEMP_FAILURE_RETRY(fstat(directory_fd, &stat_buffer)) != 0) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("stat application app-data directory", error, error_size);
    }
    const mode_t permissions = stat_buffer.st_mode & 0777;
    if (!S_ISDIR(stat_buffer.st_mode) || stat_buffer.st_uid != expected_uid ||
        stat_buffer.st_gid != expected_uid || (permissions & 0700) != 0700 ||
        (permissions & 0022) != 0 ||
        (expected_inode != 0 && static_cast<uint64_t>(stat_buffer.st_ino) != expected_inode)) {
        close(directory_fd);
        SetError(error, error_size,
                 "application app-data directory metadata does not match installd receipt");
        return -EPERM;
    }

    char label[kApplicationBindSelinuxLabelCapacity] = {};
    const ssize_t label_length =
            fgetxattr(directory_fd, "security.selinux", label, sizeof(label) - 1);
    const int label_errno = errno;
    close(directory_fd);
    if (label_length <= 0) {
        errno = label_errno;
        return ErrnoStatus("read application app-data SELinux label", error, error_size);
    }
    size_t label_size = static_cast<size_t>(label_length);
    if (label[label_size - 1] == '\0') --label_size;
    const std::string_view label_view(label, label_size);
    constexpr std::string_view kObjectLabelPrefix = "u:object_r:";
    if (label_view.compare(0, kObjectLabelPrefix.size(), kObjectLabelPrefix) != 0 ||
        label_view.find(":s0") == std::string_view::npos ||
        label_view.size() >= kApplicationBindSelinuxLabelCapacity) {
        SetError(error, error_size, "application app-data directory has an invalid SELinux label");
        return -EPERM;
    }

    metadata->device = static_cast<uint64_t>(stat_buffer.st_dev);
    metadata->inode = static_cast<uint64_t>(stat_buffer.st_ino);
    metadata->uid = static_cast<uint32_t>(stat_buffer.st_uid);
    metadata->gid = static_cast<uint32_t>(stat_buffer.st_gid);
    metadata->mode = static_cast<uint32_t>(permissions);
    std::memset(metadata->selinux_label, 0, sizeof(metadata->selinux_label));
    std::memcpy(metadata->selinux_label, label_view.data(), label_view.size());
    return 0;
}

int32_t ErrnoStatus(const char* operation, char* error, size_t error_size) {
    const int saved_errno = errno;
    SetError(error, error_size,
             StringPrintf("%s failed: %s", operation, std::strerror(saved_errno)));
    return -saved_errno;
}

constexpr mode_t kPackageInstallerStageDirectoryMode = 0775;
constexpr size_t kFileBridgeMessageLength = 8;
constexpr int32_t kFileBridgeWrite = 1;
constexpr int32_t kFileBridgeFsync = 2;
constexpr int32_t kFileBridgeClose = 3;

bool ValidStageDirectoryLeaf(const char* leaf_name) {
    return ValidExtFilename(leaf_name) && std::strchr(leaf_name, '\\') == nullptr;
}

bool CopyCanonicalStagePath(const std::string& root, const char* leaf_name,
                            NativeStorageStageDirectoryIdentity* identity, char* error,
                            size_t error_size) {
    const std::string path = root + "/" + leaf_name;
    if (path.size() >= sizeof(identity->canonical_path)) {
        SetError(error, error_size, "PackageInstaller stage path is too long");
        return false;
    }
    std::memset(identity->canonical_path, 0, sizeof(identity->canonical_path));
    std::memcpy(identity->canonical_path, path.c_str(), path.size());
    return true;
}

int32_t OpenCanonicalStageRoot(const char* stage_root, int* root_fd, std::string* canonical_root,
                               char* error, size_t error_size) {
    if (stage_root == nullptr || stage_root[0] != '/' || root_fd == nullptr ||
        canonical_root == nullptr || std::strcmp(stage_root, "/") == 0) {
        SetError(error, error_size, "invalid PackageInstaller stage root");
        return -EINVAL;
    }
    char canonical[PATH_MAX] = {};
    if (realpath(stage_root, canonical) == nullptr) {
        return ErrnoStatus("realpath PackageInstaller stage root", error, error_size);
    }
    if (std::strcmp(stage_root, canonical) != 0) {
        SetError(error, error_size, "PackageInstaller stage root is not canonical");
        return -EINVAL;
    }
    const int fd =
            TEMP_FAILURE_RETRY(open(canonical, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (fd < 0) return ErrnoStatus("open PackageInstaller stage root", error, error_size);
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(fd, &metadata)) != 0) {
        const int saved_errno = errno;
        close(fd);
        errno = saved_errno;
        return ErrnoStatus("stat PackageInstaller stage root", error, error_size);
    }
    if (!S_ISDIR(metadata.st_mode) || metadata.st_dev == 0) {
        close(fd);
        SetError(error, error_size, "PackageInstaller stage root is not a usable directory");
        return -EINVAL;
    }
    *root_fd = fd;
    *canonical_root = canonical;
    return 0;
}

int32_t OpenVerifiedStageDirectoryAtRoot(int root_fd, const std::string& canonical_root,
                                         const char* leaf_name, uint64_t expected_device,
                                         uint64_t expected_inode,
                                         NativeStorageStageDirectoryIdentity* identity,
                                         int* directory_fd, char* error, size_t error_size) {
    if (!ValidStageDirectoryLeaf(leaf_name) || identity == nullptr || directory_fd == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stage directory request");
        return -EINVAL;
    }
    const int fd = TEMP_FAILURE_RETRY(
            openat(root_fd, leaf_name, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (fd < 0) return ErrnoStatus("open PackageInstaller stage directory", error, error_size);
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(fd, &metadata)) != 0) {
        const int saved_errno = errno;
        close(fd);
        errno = saved_errno;
        return ErrnoStatus("stat PackageInstaller stage directory", error, error_size);
    }
    if (!S_ISDIR(metadata.st_mode) || metadata.st_dev == 0 || metadata.st_ino == 0) {
        close(fd);
        SetError(error, error_size, "PackageInstaller stage is not a usable directory");
        return -EINVAL;
    }
    if ((expected_device != 0 && static_cast<uint64_t>(metadata.st_dev) != expected_device) ||
        (expected_inode != 0 && static_cast<uint64_t>(metadata.st_ino) != expected_inode)) {
        close(fd);
        SetError(error, error_size, "PackageInstaller stage directory was replaced");
        return -ESTALE;
    }
    identity->device = static_cast<uint64_t>(metadata.st_dev);
    identity->inode = static_cast<uint64_t>(metadata.st_ino);
    if (!CopyCanonicalStagePath(canonical_root, leaf_name, identity, error, error_size)) {
        close(fd);
        return -ENAMETOOLONG;
    }
    *directory_fd = fd;
    return 0;
}

int32_t OpenVerifiedStageDirectory(const char* stage_root, const char* leaf_name,
                                   uint64_t expected_device, uint64_t expected_inode,
                                   NativeStorageStageDirectoryIdentity* identity, int* directory_fd,
                                   char* error, size_t error_size) {
    int root_fd = -1;
    std::string canonical_root;
    const int32_t root_status =
            OpenCanonicalStageRoot(stage_root, &root_fd, &canonical_root, error, error_size);
    if (root_status != 0) return root_status;
    const int32_t directory_status =
            OpenVerifiedStageDirectoryAtRoot(root_fd, canonical_root, leaf_name, expected_device,
                                             expected_inode, identity, directory_fd, error,
                                             error_size);
    const int saved_errno = errno;
    close(root_fd);
    errno = saved_errno;
    return directory_status;
}

int32_t VerifyStageDirectoryIdentity(const std::string& stage_root, const std::string& leaf_name,
                                     uint64_t expected_device, uint64_t expected_inode,
                                     std::string* error_message) {
    NativeStorageStageDirectoryIdentity identity{};
    char error[NATIVE_STORAGE_APP_DATA_ERROR_CAPACITY] = {};
    int directory_fd = -1;
    const int32_t status = OpenVerifiedStageDirectory(stage_root.c_str(), leaf_name.c_str(),
                                                      expected_device, expected_inode, &identity,
                                                      &directory_fd, error, sizeof(error));
    if (directory_fd >= 0) close(directory_fd);
    if (status != 0 && error_message != nullptr) *error_message = error;
    return status;
}

int32_t OpenLeaseStageFile(const char* stage_root, const char* leaf_name, uint64_t expected_device,
                           uint64_t expected_inode, const char* name, uint32_t mode, int* target_fd,
                           char* error, size_t error_size) {
    if (!ValidExtFilename(name) || target_fd == nullptr || (mode != 0644 && mode != 0640)) {
        SetError(error, error_size, "invalid PackageInstaller stage write");
        return -EINVAL;
    }
    *target_fd = -1;
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    const int32_t status =
            OpenVerifiedStageDirectory(stage_root, leaf_name, expected_device, expected_inode,
                                       &identity, &directory_fd, error, error_size);
    if (status != 0) return status;
    const int fd = TEMP_FAILURE_RETRY(
            openat(directory_fd, name, O_CREAT | O_WRONLY | O_CLOEXEC | O_NOFOLLOW, mode));
    const int open_errno = errno;
    close(directory_fd);
    if (fd < 0) {
        errno = open_errno;
        return ErrnoStatus("open PackageInstaller stage file", error, error_size);
    }
    *target_fd = fd;
    return 0;
}

bool ValidChecksumApkName(const char* apk_name) {
    if (!ValidExtFilename(apk_name) || std::strchr(apk_name, '\\') != nullptr) return false;
    const std::string_view name(apk_name);
    constexpr std::string_view extension = ".apk";
    return name.size() >= extension.size() &&
            name.substr(name.size() - extension.size()) == extension;
}

int32_t ChecksumFileIdentityFromFd(int fd, uint64_t expected_device, uint64_t expected_inode,
                                   NativeStorageChecksumFileIdentity* identity, char* error,
                                   size_t error_size) {
    if (fd < 0 || identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum file descriptor");
        return -EINVAL;
    }
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(fd, &metadata)) != 0) {
        return ErrnoStatus("stat PackageInstaller checksum file", error, error_size);
    }
    if (!S_ISREG(metadata.st_mode) || metadata.st_dev == 0 || metadata.st_ino == 0 ||
        metadata.st_size < 0) {
        SetError(error, error_size, "PackageInstaller checksum target is not a regular file");
        return -EINVAL;
    }
    if ((expected_device != 0 && static_cast<uint64_t>(metadata.st_dev) != expected_device) ||
        (expected_inode != 0 && static_cast<uint64_t>(metadata.st_ino) != expected_inode)) {
        SetError(error, error_size, "PackageInstaller checksum file was replaced");
        return -ESTALE;
    }
    identity->device = static_cast<uint64_t>(metadata.st_dev);
    identity->inode = static_cast<uint64_t>(metadata.st_ino);
    identity->size = static_cast<uint64_t>(metadata.st_size);
    return 0;
}

int32_t OpenChecksumFileAt(int directory_fd, const char* name, uint64_t expected_device,
                           uint64_t expected_inode, int* file_fd,
                           NativeStorageChecksumFileIdentity* identity, char* error,
                           size_t error_size) {
    if (directory_fd < 0 || !ValidExtFilename(name) || std::strchr(name, '\\') != nullptr ||
        file_fd == nullptr || identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum file request");
        return -EINVAL;
    }
    *file_fd = -1;
    const int fd = TEMP_FAILURE_RETRY(openat(directory_fd, name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (fd < 0) return ErrnoStatus("open PackageInstaller checksum file", error, error_size);
    const int32_t status = ChecksumFileIdentityFromFd(fd, expected_device, expected_inode, identity,
                                                      error, error_size);
    if (status != 0) {
        close(fd);
        return status;
    }
    *file_fd = fd;
    return 0;
}

void CloseChecksumBundle(NativeStorageChecksumFileBundle* bundle) {
    if (bundle == nullptr) return;
    if (bundle->apk_fd >= 0) close(bundle->apk_fd);
    if (bundle->digests_fd >= 0) close(bundle->digests_fd);
    if (bundle->signature_fd >= 0) close(bundle->signature_fd);
    bundle->apk_fd = -1;
    bundle->digests_fd = -1;
    bundle->signature_fd = -1;
}

int32_t ValidationFileIdentityFromFd(int fd, uint64_t expected_device, uint64_t expected_inode,
                                     uint64_t expected_size,
                                     NativeStorageValidationFileIdentity* identity, char* error,
                                     size_t error_size) {
    if (fd < 0 || identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation file descriptor");
        return -EINVAL;
    }
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(fd, &metadata)) != 0) {
        return ErrnoStatus("stat PackageInstaller validation file", error, error_size);
    }
    if (!S_ISREG(metadata.st_mode) || metadata.st_dev == 0 || metadata.st_ino == 0 ||
        metadata.st_size < 0) {
        SetError(error, error_size, "PackageInstaller validation entry is not a regular file");
        return -EINVAL;
    }
    if ((expected_device != 0 && static_cast<uint64_t>(metadata.st_dev) != expected_device) ||
        (expected_inode != 0 && static_cast<uint64_t>(metadata.st_ino) != expected_inode) ||
        (expected_size != UINT64_MAX && static_cast<uint64_t>(metadata.st_size) != expected_size)) {
        SetError(error, error_size, "PackageInstaller validation file was replaced");
        return -ESTALE;
    }
    identity->device = static_cast<uint64_t>(metadata.st_dev);
    identity->inode = static_cast<uint64_t>(metadata.st_ino);
    identity->size = static_cast<uint64_t>(metadata.st_size);
    return 0;
}

int32_t OpenValidationFileAt(int directory_fd, const char* name, uint64_t expected_device,
                             uint64_t expected_inode, uint64_t expected_size, int* file_fd,
                             NativeStorageValidationFileIdentity* identity, char* error,
                             size_t error_size) {
    if (directory_fd < 0 || !ValidExtFilename(name) || std::strchr(name, '\\') != nullptr ||
        file_fd == nullptr || identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation file request");
        return -EINVAL;
    }
    *file_fd = -1;
    const int fd = TEMP_FAILURE_RETRY(openat(directory_fd, name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (fd < 0) return ErrnoStatus("open PackageInstaller validation file", error, error_size);
    const int32_t status = ValidationFileIdentityFromFd(fd, expected_device, expected_inode,
                                                        expected_size, identity, error, error_size);
    if (status != 0) {
        close(fd);
        return status;
    }
    *file_fd = fd;
    return 0;
}

int32_t ListValidationFileNames(int directory_fd, std::vector<std::string>* names, char* error,
                                size_t error_size) {
    if (directory_fd < 0 || names == nullptr) return -EINVAL;
    const int scan_fd = TEMP_FAILURE_RETRY(dup(directory_fd));
    if (scan_fd < 0) return ErrnoStatus("duplicate PackageInstaller validation directory", error,
                                       error_size);
    DIR* directory = fdopendir(scan_fd);
    if (directory == nullptr) {
        const int saved_errno = errno;
        close(scan_fd);
        errno = saved_errno;
        return ErrnoStatus("open PackageInstaller validation directory stream", error, error_size);
    }
    names->clear();
    errno = 0;
    while (dirent* entry = readdir(directory)) {
        if (std::strcmp(entry->d_name, ".") == 0 || std::strcmp(entry->d_name, "..") == 0) {
            continue;
        }
        if (!ValidExtFilename(entry->d_name) || std::strchr(entry->d_name, '\\') != nullptr) {
            closedir(directory);
            SetError(error, error_size, "PackageInstaller stage contains an invalid file name");
            return -EINVAL;
        }
        struct stat metadata {};
        if (TEMP_FAILURE_RETRY(fstatat(directory_fd, entry->d_name, &metadata,
                                      AT_SYMLINK_NOFOLLOW)) != 0) {
            const int saved_errno = errno;
            closedir(directory);
            errno = saved_errno;
            return ErrnoStatus("stat PackageInstaller validation entry", error, error_size);
        }
        if (S_ISDIR(metadata.st_mode)) continue;
        if (!S_ISREG(metadata.st_mode)) {
            closedir(directory);
            SetError(error, error_size,
                     "PackageInstaller stage contains a non-regular validation entry");
            return -EINVAL;
        }
        names->emplace_back(entry->d_name);
        errno = 0;
    }
    const int scan_errno = errno;
    closedir(directory);
    if (scan_errno != 0) {
        errno = scan_errno;
        return ErrnoStatus("enumerate PackageInstaller validation directory", error, error_size);
    }
    std::sort(names->begin(), names->end());
    return 0;
}

int32_t RenameNoReplaceAt(int old_directory_fd, const char* old_name, int new_directory_fd,
                          const char* new_name, char* error, size_t error_size) {
    if (TEMP_FAILURE_RETRY(syscall(SYS_renameat2, old_directory_fd, old_name, new_directory_fd,
                                   new_name, RENAME_NOREPLACE)) == 0) {
        return 0;
    }
    return ErrnoStatus("rename PackageInstaller validation file", error, error_size);
}

int32_t WriteAll(int fd, const uint8_t* bytes, size_t byte_count, char* error,
                 size_t error_size) {
    size_t written = 0;
    while (written < byte_count) {
        const ssize_t result = TEMP_FAILURE_RETRY(write(fd, bytes + written, byte_count - written));
        if (result <= 0) return ErrnoStatus("write PackageInstaller validation sidecar", error,
                                           error_size);
        written += static_cast<size_t>(result);
    }
    return 0;
}

int32_t CreateValidationTempFile(int directory_fd, std::string* name, int* fd, char* error,
                                 size_t error_size) {
    if (directory_fd < 0 || name == nullptr || fd == nullptr) return -EINVAL;
    for (int attempt = 0; attempt < 32; ++attempt) {
        uint64_t random = 0;
        if (TEMP_FAILURE_RETRY(getrandom(&random, sizeof(random), 0)) != sizeof(random)) {
            return ErrnoStatus("obtain PackageInstaller validation temporary name", error,
                               error_size);
        }
        *name = StringPrintf(".inherit-%016llx.tmp",
                             static_cast<unsigned long long>(random));
        *fd = TEMP_FAILURE_RETRY(openat(directory_fd, name->c_str(),
                                        O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC | O_NOFOLLOW,
                                        0600));
        if (*fd >= 0) return 0;
        if (errno != EEXIST) {
            return ErrnoStatus("create PackageInstaller validation temporary file", error,
                               error_size);
        }
    }
    SetError(error, error_size, "could not allocate PackageInstaller validation temporary name");
    return -EEXIST;
}

int32_t OpenValidationTargetParent(int stage_fd, const char* relative_path, int* parent_fd,
                                   std::string* leaf, char* error, size_t error_size) {
    if (stage_fd < 0 || relative_path == nullptr || relative_path[0] == '\0' ||
        relative_path[0] == '/' || parent_fd == nullptr || leaf == nullptr) {
        SetError(error, error_size, "invalid inherited-file target");
        return -EINVAL;
    }
    std::string_view remaining(relative_path);
    int current_fd = TEMP_FAILURE_RETRY(dup(stage_fd));
    if (current_fd < 0) {
        return ErrnoStatus("duplicate inherited-file target directory", error, error_size);
    }
    while (true) {
        const size_t separator = remaining.find('/');
        const std::string_view component = remaining.substr(0, separator);
        if (component.empty() || component == "." || component == ".." || component.size() > 255 ||
            component.find('\\') != std::string_view::npos) {
            close(current_fd);
            SetError(error, error_size, "invalid inherited-file target component");
            return -EINVAL;
        }
        if (separator == std::string_view::npos) {
            *leaf = std::string(component);
            *parent_fd = current_fd;
            return 0;
        }
        const std::string directory(component);
        int next_fd = TEMP_FAILURE_RETRY(
                openat(current_fd, directory.c_str(), O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
        if (next_fd < 0 && errno == ENOENT) {
            if (TEMP_FAILURE_RETRY(mkdirat(current_fd, directory.c_str(), 0755)) != 0 &&
                errno != EEXIST) {
                const int saved_errno = errno;
                close(current_fd);
                errno = saved_errno;
                return ErrnoStatus("create inherited-file target directory", error, error_size);
            }
            next_fd = TEMP_FAILURE_RETRY(openat(current_fd, directory.c_str(),
                                                O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
        }
        if (next_fd < 0) {
            const int saved_errno = errno;
            close(current_fd);
            errno = saved_errno;
            return ErrnoStatus("open inherited-file target directory", error, error_size);
        }
        close(current_fd);
        current_fd = next_fd;
        remaining.remove_prefix(separator + 1);
    }
}

int32_t CopyExactInheritedFile(int source_fd, uint64_t source_size, int target_parent_fd,
                               const char* target_leaf, NativeStorageValidationFileIdentity* identity,
                               int* target_fd, char* error, size_t error_size) {
    std::string temporary_name;
    int temporary_fd = -1;
    int32_t status = CreateValidationTempFile(target_parent_fd, &temporary_name, &temporary_fd,
                                              error, error_size);
    std::array<uint8_t, 128 * 1024> buffer{};
    uint64_t copied = 0;
    while (status == 0 && copied < source_size) {
        const size_t requested = static_cast<size_t>(
                std::min<uint64_t>(buffer.size(), source_size - copied));
        const ssize_t count = TEMP_FAILURE_RETRY(
                pread(source_fd, buffer.data(), requested, static_cast<off_t>(copied)));
        if (count <= 0) {
            status = count == 0
                    ? -ESTALE
                    : ErrnoStatus("read inherited-file source", error, error_size);
            if (count == 0) {
                SetError(error, error_size, "inherited-file source size changed during copy");
            }
            break;
        }
        status = WriteAll(temporary_fd, buffer.data(), static_cast<size_t>(count), error,
                          error_size);
        copied += static_cast<uint64_t>(count);
    }
    if (status == 0 && TEMP_FAILURE_RETRY(fchmod(temporary_fd, 0644)) != 0) {
        status = ErrnoStatus("chmod inherited-file copy", error, error_size);
    }
    if (status == 0 && TEMP_FAILURE_RETRY(fsync(temporary_fd)) != 0) {
        status = ErrnoStatus("fsync inherited-file copy", error, error_size);
    }
    if (temporary_fd >= 0) close(temporary_fd);
    if (status == 0) {
        status = RenameNoReplaceAt(target_parent_fd, temporary_name.c_str(), target_parent_fd,
                                   target_leaf, error, error_size);
    }
    if (status != 0) {
        unlinkat(target_parent_fd, temporary_name.c_str(), 0);
        return status;
    }
    return OpenValidationFileAt(target_parent_fd, target_leaf, 0, 0, source_size, target_fd,
                                identity, error, error_size);
}

uint32_t ReadLittleEndianUint32(const uint8_t* bytes) {
    return static_cast<uint32_t>(bytes[0]) | (static_cast<uint32_t>(bytes[1]) << 8) |
            (static_cast<uint32_t>(bytes[2]) << 16) |
            (static_cast<uint32_t>(bytes[3]) << 24);
}

bool ReadV4ByteArray(const uint8_t* bytes, size_t size, size_t* offset, const uint8_t** value,
                     size_t* value_size) {
    if (bytes == nullptr || offset == nullptr || value == nullptr || value_size == nullptr ||
        *offset > size || size - *offset < sizeof(uint32_t)) {
        return false;
    }
    const uint32_t length = ReadLittleEndianUint32(bytes + *offset);
    *offset += sizeof(uint32_t);
    if (length > size - *offset) return false;
    *value = bytes + *offset;
    *value_size = length;
    *offset += length;
    return true;
}

int32_t ParseIncFsV4MerkleFact(const uint8_t* signature, size_t signature_size, uint64_t file_size,
                               NativeStorageChecksumMerkleFact* fact, char* error,
                               size_t error_size) {
    // android.os.incremental.V4Signature is little-endian: version, length-prefixed hashingInfo,
    // then length-prefixed signingInfos. Storage parses only the kernel-enforced hashingInfo and
    // returns the complete signature for apkverify to authenticate; it does not duplicate APK
    // signature verification.
    if (signature == nullptr || fact == nullptr || signature_size < 12 ||
        ReadLittleEndianUint32(signature) != 2) {
        SetError(error, error_size, "IncFS v4 signature has an unsupported envelope");
        return -EINVAL;
    }
    size_t envelope_offset = sizeof(uint32_t);
    const uint8_t* hashing_info = nullptr;
    size_t hashing_info_size = 0;
    const uint8_t* signing_infos = nullptr;
    size_t signing_infos_size = 0;
    if (!ReadV4ByteArray(signature, signature_size, &envelope_offset, &hashing_info,
                         &hashing_info_size) ||
        !ReadV4ByteArray(signature, signature_size, &envelope_offset, &signing_infos,
                         &signing_infos_size) ||
        signing_infos_size == 0 || envelope_offset != signature_size || hashing_info_size < 13) {
        SetError(error, error_size, "IncFS v4 signature is truncated");
        return -EINVAL;
    }
    if (ReadLittleEndianUint32(hashing_info) != 1 || hashing_info[4] != 12) {
        SetError(error, error_size, "IncFS v4 signature is not SHA-256 with 4K blocks");
        return -EINVAL;
    }
    size_t hashing_offset = 5;
    const uint8_t* salt = nullptr;
    size_t salt_size = 0;
    const uint8_t* root_hash = nullptr;
    size_t root_hash_size = 0;
    if (!ReadV4ByteArray(hashing_info, hashing_info_size, &hashing_offset, &salt, &salt_size) ||
        !ReadV4ByteArray(hashing_info, hashing_info_size, &hashing_offset, &root_hash,
                         &root_hash_size) ||
        hashing_offset != hashing_info_size || salt_size > sizeof(fact->salt) ||
        root_hash_size != sizeof(fact->digest)) {
        SetError(error, error_size, "IncFS v4 hashing information is invalid");
        return -EINVAL;
    }
    fact->kind = NATIVE_STORAGE_CHECKSUM_MERKLE_INCFS_V4_SHA256_4K;
    fact->file_size = file_size;
    fact->salt_size = static_cast<uint32_t>(salt_size);
    fact->incfs_signature_size = static_cast<uint32_t>(signature_size);
    std::memcpy(fact->digest, root_hash, root_hash_size);
    if (salt_size != 0) std::memcpy(fact->salt, salt, salt_size);
    std::memcpy(fact->incfs_signature, signature, signature_size);
    (void)signing_infos;
    return 0;
}

class PackageInstallerFileBridgeState : public android::RefBase {
public:
    PackageInstallerFileBridgeState(std::string stage_root, std::string leaf_name,
                                    uint64_t expected_device, uint64_t expected_inode,
                                    int target_fd, int server_fd, int control_fd,
                                    NativeStorageStageWriterAuthorizeCallback authorize,
                                    NativeStorageStageWriterClosedCallback closed,
                                    void* callback_context)
          : stage_root_(std::move(stage_root)),
            leaf_name_(std::move(leaf_name)),
            expected_device_(expected_device),
            expected_inode_(expected_inode),
            target_fd_(target_fd),
            server_fd_(server_fd),
            control_fd_(control_fd),
            authorize_(authorize),
            closed_(closed),
            callback_context_(callback_context) {}

    ~PackageInstallerFileBridgeState() {
        std::lock_guard<std::mutex> guard(mutex_);
        CloseFdLocked(&target_fd_);
        CloseFdLocked(&server_fd_);
        CloseFdLocked(&control_fd_);
    }

    int32_t Start(std::string* error_message) {
        auto* thread_state = new (std::nothrow) sp<PackageInstallerFileBridgeState>(this);
        if (thread_state == nullptr) {
            if (error_message != nullptr) {
                *error_message = "allocate PackageInstaller FileBridge worker state";
            }
            return -ENOMEM;
        }

        pthread_attr_t attributes;
        int error = pthread_attr_init(&attributes);
        if (error != 0) {
            delete thread_state;
            if (error_message != nullptr) {
                *error_message = StringPrintf("initialize PackageInstaller FileBridge worker: %s",
                                              std::strerror(error));
            }
            return -error;
        }
        error = pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED);
        if (error != 0) {
            (void)pthread_attr_destroy(&attributes);
            delete thread_state;
            if (error_message != nullptr) {
                *error_message = StringPrintf("detach PackageInstaller FileBridge worker: %s",
                                              std::strerror(error));
            }
            return -error;
        }
        pthread_t thread;
        error = pthread_create(&thread, &attributes, &PackageInstallerFileBridgeState::ThreadMain,
                               thread_state);
        (void)pthread_attr_destroy(&attributes);
        if (error != 0) {
            delete thread_state;
            if (error_message != nullptr) {
                *error_message = StringPrintf("start PackageInstaller FileBridge worker: %s",
                                              std::strerror(error));
            }
            return -error;
        }
        return 0;
    }

    int32_t Activate(std::string* error_message) {
        std::lock_guard<std::mutex> guard(mutex_);
        if (finished_) {
            if (error_message != nullptr) *error_message = "PackageInstaller FileBridge is closed";
            return -EPIPE;
        }
        activated_ = true;
        start_cv_.notify_all();
        return 0;
    }

    int32_t Fsync(std::string* error_message) { return FsyncTarget(error_message); }

    int32_t Close(std::string* error_message) {
        int32_t status = FsyncTarget(error_message);
        std::unique_lock<std::mutex> lock(mutex_);
        if (finished_) return status == 0 ? terminal_status_ : status;
        if (status == 0) {
            terminal_requested_ = true;
            terminal_status_ = 0;
            terminal_error_.clear();
        } else {
            terminal_requested_ = true;
            terminal_status_ = status;
            terminal_error_ = error_message == nullptr ? "FileBridge close failed" : *error_message;
        }
        ShutdownControlLocked();
        finished_cv_.wait(lock, [this]() { return finished_; });
        return status;
    }

    int32_t Revoke(std::string* error_message) {
        std::unique_lock<std::mutex> lock(mutex_);
        if (finished_) return 0;
        terminal_requested_ = true;
        terminal_status_ = -ECANCELED;
        terminal_error_ = "PackageInstaller FileBridge revoked";
        ShutdownControlLocked();
        finished_cv_.wait(lock, [this]() { return finished_; });
        if (error_message != nullptr) error_message->clear();
        return 0;
    }

private:
    static void* ThreadMain(void* opaque) {
        auto* retained = static_cast<sp<PackageInstallerFileBridgeState>*>(opaque);
        sp<PackageInstallerFileBridgeState> self = std::move(*retained);
        delete retained;
        self->Run();
        return nullptr;
    }

    static void CloseFdLocked(int* fd) {
        if (*fd >= 0) {
            close(*fd);
            *fd = -1;
        }
    }

    void ShutdownControlLocked() {
        if (control_fd_ >= 0) {
            (void)shutdown(control_fd_, SHUT_RDWR);
        }
        start_cv_.notify_all();
    }

    int32_t AuthorizationStatus(std::string* error_message) {
        // Complete() returns the Rust callback context exactly once.  Keep this lock through the
        // callback so a concurrent completion cannot clear/free that context between our load
        // and invocation.  The callback only rechecks Storage's registry; it never re-enters
        // this bridge mutex.
        std::lock_guard<std::mutex> guard(mutex_);
        if (finished_ || authorize_ == nullptr || callback_context_ == nullptr) {
            if (error_message != nullptr) {
                *error_message = "PackageInstaller FileBridge is closed";
            }
            return -EPIPE;
        }
        char error[NATIVE_STORAGE_APP_DATA_ERROR_CAPACITY] = {};
        const int32_t status = authorize_(callback_context_, error, sizeof(error));
        if (status != 0 && error_message != nullptr) {
            *error_message = error[0] == '\0' ? "PackageInstaller stage lease is stale" : error;
        }
        return status == 0 ? 0 : status;
    }

    int32_t TerminalStatusLocked(std::string* error_message) const {
        if (!terminal_requested_) return 0;
        if (error_message != nullptr) *error_message = terminal_error_;
        return terminal_status_ == 0 ? -ECANCELED : terminal_status_;
    }

    int32_t CompletionStatusLocked() const { return terminal_requested_ ? terminal_status_ : 0; }

    int32_t VerifyAndLockTarget(std::unique_lock<std::mutex>* lock, std::string* error_message) {
        *lock = std::unique_lock<std::mutex>(mutex_);
        const int32_t terminal = TerminalStatusLocked(error_message);
        if (terminal != 0) return terminal;
        if (target_fd_ < 0) {
            if (error_message != nullptr)
                *error_message = "PackageInstaller FileBridge target is closed";
            return -EPIPE;
        }
        const int32_t status =
                VerifyStageDirectoryIdentity(stage_root_, leaf_name_, expected_device_,
                                             expected_inode_, error_message);
        if (status != 0) return status;
        return 0;
    }

    int32_t FsyncTarget(std::string* error_message) {
        const int32_t authorization = AuthorizationStatus(error_message);
        if (authorization != 0) return authorization;
        std::unique_lock<std::mutex> lock;
        const int32_t status = VerifyAndLockTarget(&lock, error_message);
        if (status != 0) return status;
        if (TEMP_FAILURE_RETRY(fsync(target_fd_)) != 0) {
            const int saved_errno = errno;
            if (error_message != nullptr) {
                *error_message = StringPrintf("fsync PackageInstaller FileBridge target failed: %s",
                                              std::strerror(saved_errno));
            }
            return -saved_errno;
        }
        return 0;
    }

    int32_t WriteTarget(const uint8_t* data, size_t size, std::string* error_message) {
        const int32_t authorization = AuthorizationStatus(error_message);
        if (authorization != 0) return authorization;
        std::unique_lock<std::mutex> lock;
        const int32_t status = VerifyAndLockTarget(&lock, error_message);
        if (status != 0) return status;
        size_t written = 0;
        while (written < size) {
            const ssize_t count = TEMP_FAILURE_RETRY(
                    write(target_fd_, data + written, static_cast<size_t>(size - written)));
            if (count < 0) {
                const int saved_errno = errno;
                if (error_message != nullptr) {
                    *error_message =
                            StringPrintf("write PackageInstaller FileBridge target failed: %s",
                                         std::strerror(saved_errno));
                }
                return -saved_errno;
            }
            if (count == 0) {
                if (error_message != nullptr) {
                    *error_message = "PackageInstaller FileBridge target made no write progress";
                }
                return -EIO;
            }
            written += static_cast<size_t>(count);
        }
        return 0;
    }

    int32_t CloseTargetAfterFsync(std::string* error_message) {
        const int32_t authorization = AuthorizationStatus(error_message);
        if (authorization != 0) return authorization;
        std::unique_lock<std::mutex> lock;
        const int32_t status = VerifyAndLockTarget(&lock, error_message);
        if (status != 0) return status;
        if (TEMP_FAILURE_RETRY(fsync(target_fd_)) != 0) {
            const int saved_errno = errno;
            if (error_message != nullptr) {
                *error_message = StringPrintf("fsync PackageInstaller FileBridge target failed: %s",
                                              std::strerror(saved_errno));
            }
            return -saved_errno;
        }
        CloseFdLocked(&target_fd_);
        return 0;
    }

    int32_t WriteServer(const uint8_t* data, size_t size, std::string* error_message) {
        size_t written = 0;
        while (written < size) {
            const ssize_t count =
                    TEMP_FAILURE_RETRY(send(server_fd_, data + written,
                                            static_cast<size_t>(size - written), MSG_NOSIGNAL));
            if (count < 0) {
                const int saved_errno = errno;
                if (error_message != nullptr) {
                    *error_message = StringPrintf("write PackageInstaller FileBridge "
                                                  "acknowledgement failed: %s",
                                                  std::strerror(saved_errno));
                }
                return -saved_errno;
            }
            if (count == 0) {
                if (error_message != nullptr) {
                    *error_message = "PackageInstaller FileBridge acknowledgement made no progress";
                }
                return -EIO;
            }
            written += static_cast<size_t>(count);
        }
        return 0;
    }

    bool WaitForActivation(int32_t* status, std::string* error_message) {
        std::unique_lock<std::mutex> lock(mutex_);
        start_cv_.wait(lock, [this]() { return activated_ || terminal_requested_; });
        if (activated_) return true;
        *status = terminal_status_ == 0 ? -ECANCELED : terminal_status_;
        *error_message = terminal_error_;
        return false;
    }

    int32_t ProcessWrite(const std::array<uint8_t, kFileBridgeMessageLength>& header,
                         std::string* error_message) {
        uint32_t encoded_length = 0;
        std::memcpy(&encoded_length, header.data() + sizeof(uint32_t), sizeof(encoded_length));
        const int32_t length = static_cast<int32_t>(ntohl(encoded_length));
        if (length < 0) {
            if (error_message != nullptr)
                *error_message = "negative PackageInstaller FileBridge write length";
            return -EPROTO;
        }
        std::array<uint8_t, 8192> buffer{};
        int32_t remaining = length;
        while (remaining > 0) {
            const size_t requested = std::min(buffer.size(), static_cast<size_t>(remaining));
            const ssize_t count = TEMP_FAILURE_RETRY(read(server_fd_, buffer.data(), requested));
            if (count < 0) {
                const int saved_errno = errno;
                if (error_message != nullptr) {
                    *error_message =
                            StringPrintf("read PackageInstaller FileBridge payload failed: %s",
                                         std::strerror(saved_errno));
                }
                return -saved_errno;
            }
            if (count == 0) {
                if (error_message != nullptr)
                    *error_message = "unexpected EOF in FileBridge payload";
                return -EPIPE;
            }
            const int32_t write_status =
                    WriteTarget(buffer.data(), static_cast<size_t>(count), error_message);
            if (write_status != 0) return write_status;
            remaining -= static_cast<int32_t>(count);
        }
        return 0;
    }

    int32_t ProcessFsync(const std::array<uint8_t, kFileBridgeMessageLength>& header,
                         std::string* error_message) {
        const int32_t status = FsyncTarget(error_message);
        if (status != 0) return status;
        return WriteServer(header.data(), header.size(), error_message);
    }

    int32_t ProcessClose(const std::array<uint8_t, kFileBridgeMessageLength>& header,
                         std::string* error_message) {
        const int32_t status = CloseTargetAfterFsync(error_message);
        if (status != 0) return status;
        return WriteServer(header.data(), header.size(), error_message);
    }

    void Run() {
        int32_t status = 0;
        std::string error_message;
        if (!WaitForActivation(&status, &error_message)) {
            Complete(status, error_message);
            return;
        }
        while (true) {
            std::array<uint8_t, kFileBridgeMessageLength> header{};
            const ssize_t count =
                    TEMP_FAILURE_RETRY(read(server_fd_, header.data(), header.size()));
            if (count == 0) {
                std::lock_guard<std::mutex> guard(mutex_);
                if (terminal_requested_) {
                    status = CompletionStatusLocked();
                    error_message = terminal_error_;
                }
                break;
            }
            if (count < 0) {
                const int saved_errno = errno;
                std::lock_guard<std::mutex> guard(mutex_);
                if (terminal_requested_) {
                    status = CompletionStatusLocked();
                    error_message = terminal_error_;
                } else {
                    status = -saved_errno;
                    error_message =
                            StringPrintf("read PackageInstaller FileBridge command failed: %s",
                                         std::strerror(saved_errno));
                }
                break;
            }
            if (static_cast<size_t>(count) != header.size()) {
                status = -EPROTO;
                error_message = "short PackageInstaller FileBridge command";
                break;
            }
            uint32_t encoded_command = 0;
            std::memcpy(&encoded_command, header.data(), sizeof(encoded_command));
            const int32_t command = static_cast<int32_t>(ntohl(encoded_command));
            switch (command) {
                case kFileBridgeWrite:
                    status = ProcessWrite(header, &error_message);
                    break;
                case kFileBridgeFsync:
                    status = ProcessFsync(header, &error_message);
                    break;
                case kFileBridgeClose:
                    status = ProcessClose(header, &error_message);
                    if (status == 0) {
                        Complete(0, std::string());
                        return;
                    }
                    break;
                default:
                    status = -EPROTO;
                    error_message = "unknown PackageInstaller FileBridge command";
                    break;
            }
            if (status != 0) break;
        }
        Complete(status, error_message);
    }

    void Complete(int32_t status, const std::string& error_message) {
        NativeStorageStageWriterClosedCallback closed = nullptr;
        void* callback_context = nullptr;
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (finished_) return;
            finished_ = true;
            terminal_requested_ = true;
            terminal_status_ = status;
            terminal_error_ = error_message;
            ShutdownControlLocked();
            CloseFdLocked(&target_fd_);
            CloseFdLocked(&server_fd_);
            CloseFdLocked(&control_fd_);
            closed = closed_;
            callback_context = callback_context_;
            closed_ = nullptr;
            callback_context_ = nullptr;
            finished_cv_.notify_all();
        }
        if (closed != nullptr) closed(callback_context, status, error_message.c_str());
    }

    const std::string stage_root_;
    const std::string leaf_name_;
    const uint64_t expected_device_;
    const uint64_t expected_inode_;
    std::mutex mutex_;
    std::condition_variable start_cv_;
    std::condition_variable finished_cv_;
    int target_fd_;
    int server_fd_;
    int control_fd_;
    bool activated_ = false;
    bool terminal_requested_ = false;
    bool finished_ = false;
    int32_t terminal_status_ = 0;
    std::string terminal_error_;
    NativeStorageStageWriterAuthorizeCallback authorize_;
    NativeStorageStageWriterClosedCallback closed_;
    void* callback_context_;
};

// This state is deliberately only a Binder transport lifetime.  It retains IVold's listener and
// a death-linked IStoraged lease only while one IVold generation is active.  StorageManager's
// Rust owner receives fixed events, mutates its DiskInfo/VolumeInfo under its existing owner lock
// on Binder entry, and posts the original asynchronous effects to its existing Handler.
class StorageVoldObserverState;

class StorageVoldListener;
class StorageVoldDeathRecipient;
class StorageStoragedDeathRecipient;

class StorageVoldObserverState : public android::RefBase {
public:
    StorageVoldObserverState(NativeStorageVoldEventCallback callback, void* callback_context,
                             NativeStorageVoldContextRef retain_context,
                             NativeStorageVoldContextRef release_context)
          : callback_(callback), callback_context_(callback_context),
            retain_context_(retain_context), release_context_(release_context) {}

    int32_t Connect(uint64_t* connected_generation, char* error, size_t error_size);
    int32_t ConnectStoraged(uint64_t* lease_generation, char* error, size_t error_size);
    int32_t GetUnlockedUsers(uint64_t generation, NativeStorageVoldReplay* replay, char* error,
                             size_t error_size);
    int32_t Reset(uint64_t generation, char* error, size_t error_size);
    int32_t OnUserAdded(uint64_t generation, int32_t user_id, int32_t user_serial,
                        int32_t shares_storage_with_user_id, char* error, size_t error_size);
    int32_t OnUserStarted(uint64_t generation, int32_t user_id, int32_t* binder_exception,
                          char* error, size_t error_size);
    int32_t OnSecureKeyguardStateChanged(uint64_t generation, bool showing,
                                         char* error, size_t error_size);
    int32_t CreateUserKey(uint64_t generation, int32_t user_id, int32_t user_serial, bool ephemeral,
                          char* error, size_t error_size);
    Status UnlockUserKey(uint64_t generation, int32_t user_id, int32_t user_serial,
                         const uint8_t* secret_hex, size_t secret_hex_len);
    Status SetUserKeyProtection(uint64_t generation, int32_t user_id,
                                const uint8_t* secret_hex, size_t secret_hex_len);
    sp<IBinder> MonitorBinder() const;
    Status Checkpoint(int32_t operation, int32_t tries, const char* message, bool retry,
                      bool* result);
    int32_t DestroyUserKey(uint64_t generation, int32_t user_id, bool* key_unavailable, char* error,
                           size_t error_size);
    int32_t PrepareUserStorage(uint64_t generation, const char* volume_uuid, int32_t user_id,
                               int32_t user_serial, int32_t storage_flags,
                               int32_t* binder_exception, char* error,
                               size_t error_size);
    int32_t DestroyUserStorage(uint64_t generation, const char* volume_uuid, int32_t user_id,
                               int32_t storage_flags, int32_t* binder_exception,
                               char* error, size_t error_size);
    int32_t Unmount(uint64_t generation, const char* session_id, char* error, size_t error_size);
    int32_t Mount(uint64_t generation, const char* volume_id, int32_t flags, int32_t user_id,
                  AIBinder* callback, char* error, size_t error_size);
    int32_t StoragedOnUserStarted(uint64_t generation, int32_t user_id,
                                  NativeStorageStoragedUserStartedReceipt* receipt,
                                  int32_t* binder_exception, char* error,
                                  size_t error_size);
    bool IsCurrentGeneration(uint64_t generation) const;
    bool IsStoragedReceiptCurrentForGeneration(uint64_t generation,
                                               uint64_t storaged_lease_generation);
    void Disconnect(uint64_t generation);
    void Stop();

    void OnDiskEvent(uint64_t generation, int32_t kind, const std::string& disk_id,
                     int32_t flags = 0, int64_t size = 0, const std::string& label = {},
                     const std::string& sys_path = {});
    void OnVoldDied(uint64_t generation);
    void OnStoragedDied(uint64_t storaged_lease_generation);
    void OnVolumeCreated(uint64_t generation, const std::string& volume_id, int32_t volume_type,
                         const std::string& disk_id, const std::string& part_guid,
                         int32_t mount_user_id);
    void OnVolumeStateChanged(uint64_t generation, const std::string& volume_id,
                              int32_t volume_state);
    void OnVolumeMetadataChanged(uint64_t generation, const std::string& volume_id,
                                 const std::string& fs_type, const std::string& fs_uuid,
                                 const std::string& fs_label);
    void OnVolumePathChanged(uint64_t generation, const std::string& volume_id,
                             const std::string& path);
    void OnVolumeInternalPathChanged(uint64_t generation, const std::string& volume_id,
                                     const std::string& path);
    void OnVolumeDestroyed(uint64_t generation, const std::string& volume_id);

private:
    bool IsActiveGeneration(uint64_t generation) const;
    bool IsStoragedReceiptCurrent(uint64_t generation, uint64_t storaged_lease_generation);
    sp<IVold> VoldForActiveGeneration(uint64_t generation, char* error, size_t error_size) const;
    int32_t StoragedForActiveGeneration(uint64_t generation, sp<IStoraged>* storaged,
                                        uint64_t* storaged_lease_generation, char* error,
                                        size_t error_size);
    bool ClearActiveIfCurrent(uint64_t generation);
    bool ClearStoragedLeaseIfCurrent(uint64_t storaged_lease_generation);
    uint64_t NextGenerationLocked();
    uint64_t NextStoragedLeaseGenerationLocked();
    void Emit(NativeStorageVoldEvent event);
    void EmitProtocolError(uint64_t generation);
    void EmitVolumeEvent(uint64_t generation, int32_t kind, const std::string& volume_id,
                         int32_t volume_type, int32_t volume_state, int32_t mount_user_id,
                         const std::string& fs_uuid, const std::string& path,
                         const std::string& disk_id = {}, const std::string& part_guid = {},
                         const std::string& fs_type = {}, const std::string& fs_label = {});

    std::atomic_bool stopped_{false};
    mutable std::mutex state_mutex_;
    std::mutex callback_mutex_;
    NativeStorageVoldEventCallback callback_;
    void* callback_context_;
    NativeStorageVoldContextRef retain_context_;
    NativeStorageVoldContextRef release_context_;
    sp<IBinder> active_binder_;
    sp<IVoldListener> active_listener_;
    sp<IBinder::DeathRecipient> active_death_recipient_;
    uint64_t active_generation_ = 0;
    uint64_t next_generation_ = 0;
    sp<IBinder> active_storaged_binder_;
    sp<IStoraged> active_storaged_;
    sp<IBinder::DeathRecipient> active_storaged_death_recipient_;
    uint64_t active_storaged_lease_generation_ = 0;
    uint64_t next_storaged_lease_generation_ = 0;
};

class StorageVoldListener final : public BnVoldListener {
public:
    StorageVoldListener(const wp<StorageVoldObserverState>& state, uint64_t generation)
          : state_(state), generation_(generation) {}

    Status onDiskCreated(const std::string& disk_id, int32_t flags) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnDiskEvent(generation_, NATIVE_STORAGE_VOLD_EVENT_DISK_CREATED,
                                                  disk_id, flags);
        return Status::ok();
    }
    Status onDiskScanned(const std::string& disk_id) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnDiskEvent(generation_, NATIVE_STORAGE_VOLD_EVENT_DISK_SCANNED,
                                                  disk_id);
        return Status::ok();
    }
    Status onDiskMetadataChanged(const std::string& disk_id, int64_t size, const std::string& label,
                                 const std::string& sys_path) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnDiskEvent(generation_, NATIVE_STORAGE_VOLD_EVENT_DISK_METADATA_CHANGED,
                                                  disk_id, 0, size, label, sys_path);
        return Status::ok();
    }
    Status onDiskDestroyed(const std::string& disk_id) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnDiskEvent(generation_, NATIVE_STORAGE_VOLD_EVENT_DISK_DESTROYED,
                                                  disk_id);
        return Status::ok();
    }

    Status onVolumeCreated(const std::string& volume_id, int32_t volume_type,
                           const std::string& disk_id, const std::string& part_guid,
                           int32_t mount_user_id) override {
        const auto state = state_.promote();
        if (state != nullptr) {
            state->OnVolumeCreated(generation_, volume_id, volume_type, disk_id, part_guid,
                                    mount_user_id);
        }
        return Status::ok();
    }

    Status onVolumeStateChanged(const std::string& volume_id, int32_t volume_state) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnVolumeStateChanged(generation_, volume_id, volume_state);
        return Status::ok();
    }

    Status onVolumeMetadataChanged(const std::string& volume_id, const std::string& fs_type,
                                   const std::string& fs_uuid, const std::string& fs_label) override {
        const auto state = state_.promote();
        if (state != nullptr) {
            state->OnVolumeMetadataChanged(generation_, volume_id, fs_type, fs_uuid, fs_label);
        }
        return Status::ok();
    }

    Status onVolumePathChanged(const std::string& volume_id, const std::string& path) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnVolumePathChanged(generation_, volume_id, path);
        return Status::ok();
    }

    Status onVolumeInternalPathChanged(const std::string& volume_id,
                                       const std::string& path) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnVolumeInternalPathChanged(generation_, volume_id, path);
        return Status::ok();
    }

    Status onVolumeDestroyed(const std::string& volume_id) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnVolumeDestroyed(generation_, volume_id);
        return Status::ok();
    }

private:
    const wp<StorageVoldObserverState> state_;
    const uint64_t generation_;
};

class StorageVoldDeathRecipient final : public IBinder::DeathRecipient {
public:
    StorageVoldDeathRecipient(const wp<StorageVoldObserverState>& state, uint64_t generation)
          : state_(state), generation_(generation) {}

    void binderDied(const wp<IBinder>&) override {
        const auto state = state_.promote();
        if (state != nullptr) state->OnVoldDied(generation_);
    }

private:
    const wp<StorageVoldObserverState> state_;
    const uint64_t generation_;
};

class StorageStoragedDeathRecipient final : public IBinder::DeathRecipient {
public:
    StorageStoragedDeathRecipient(const wp<StorageVoldObserverState>& state,
                                  uint64_t storaged_lease_generation)
          : state_(state),
            storaged_lease_generation_(storaged_lease_generation) {}

    void binderDied(const wp<IBinder>&) override {
        const auto state = state_.promote();
        if (state != nullptr) {
            state->OnStoragedDied(storaged_lease_generation_);
        }
    }

private:
    const wp<StorageVoldObserverState> state_;
    const uint64_t storaged_lease_generation_;
};

bool CopyVoldEventString(const std::string& source, char* destination, size_t destination_size) {
    if (destination == nullptr || destination_size == 0 || source.size() >= destination_size ||
        source.find('\0') != std::string::npos) {
        return false;
    }
    std::memcpy(destination, source.data(), source.size());
    return true;
}

uint64_t StorageVoldObserverState::NextGenerationLocked() {
    if (next_generation_ == UINT64_MAX) return 0;
    return ++next_generation_;
}

uint64_t StorageVoldObserverState::NextStoragedLeaseGenerationLocked() {
    if (next_storaged_lease_generation_ == UINT64_MAX) return 0;
    return ++next_storaged_lease_generation_;
}

bool StorageVoldObserverState::IsActiveGeneration(uint64_t generation) const {
    if (generation == 0 || stopped_.load(std::memory_order_acquire)) return false;
    std::lock_guard<std::mutex> guard(state_mutex_);
    return !stopped_.load(std::memory_order_relaxed) && active_generation_ == generation;
}

bool StorageVoldObserverState::IsCurrentGeneration(uint64_t generation) const {
    return IsActiveGeneration(generation);
}

bool StorageVoldObserverState::IsStoragedReceiptCurrent(uint64_t generation,
                                                        uint64_t storaged_lease_generation) {
    if (generation == 0 || storaged_lease_generation == 0 ||
        stopped_.load(std::memory_order_acquire)) {
        return false;
    }

    // A receipt spans two operations, not one shared connection. Do not resolve a replacement
    // service here: AOSP retains mStoraged until that Binder's death recipient runs.
    std::lock_guard<std::mutex> guard(state_mutex_);
    return !stopped_.load(std::memory_order_relaxed) && active_generation_ == generation &&
            active_storaged_lease_generation_ == storaged_lease_generation &&
            active_storaged_ != nullptr;
}

bool StorageVoldObserverState::IsStoragedReceiptCurrentForGeneration(
        uint64_t generation, uint64_t storaged_lease_generation) {
    return IsStoragedReceiptCurrent(generation, storaged_lease_generation);
}

sp<IVold> StorageVoldObserverState::VoldForActiveGeneration(uint64_t generation, char* error,
                                                            size_t error_size) const {
    if (generation == 0 || stopped_.load(std::memory_order_acquire)) {
        SetError(error, error_size, "vold connection generation is not active");
        return nullptr;
    }
    std::lock_guard<std::mutex> guard(state_mutex_);
    if (stopped_.load(std::memory_order_relaxed) || active_generation_ != generation ||
        active_binder_ == nullptr) {
        SetError(error, error_size, "vold connection generation is stale");
        return nullptr;
    }
    const auto vold = interface_cast<IVold>(active_binder_);
    if (vold == nullptr) {
        SetError(error, error_size, "active vold Binder has the wrong interface");
    }
    return vold;
}

int32_t StorageVoldObserverState::StoragedForActiveGeneration(uint64_t generation,
                                                              sp<IStoraged>* storaged,
                                                              uint64_t* storaged_lease_generation,
                                                              char* error, size_t error_size) {
    if (storaged == nullptr || storaged_lease_generation == nullptr || generation == 0) {
        SetError(error, error_size, "invalid storaged lease request");
        return -EINVAL;
    }
    *storaged = nullptr;
    *storaged_lease_generation = 0;
    std::lock_guard<std::mutex> guard(state_mutex_);
    if (stopped_.load(std::memory_order_acquire)) {
        SetError(error, error_size, "vold observer is stopped");
        return -ESHUTDOWN;
    }
    if (active_generation_ != generation || active_storaged_ == nullptr) {
        SetError(error, error_size, "vold operation is stale or storaged is disconnected");
        return -ESTALE;
    }
    *storaged = active_storaged_;
    *storaged_lease_generation = active_storaged_lease_generation_;
    return 0;
}

int32_t StorageVoldObserverState::ConnectStoraged(uint64_t* connected_generation,
                                                 char* error, size_t error_size) {
    if (connected_generation == nullptr) return -EINVAL;
    *connected_generation = 0;
    if (stopped_.load(std::memory_order_acquire)) return -ESHUTDOWN;

    const auto service_manager = defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error, error_size, "default Binder service manager is unavailable");
        return -ENODEV;
    }
    const auto binder = service_manager->checkService(String16("storaged"));
    if (binder == nullptr) {
        SetError(error, error_size, "storaged Binder service is unavailable");
        return -ENODEV;
    }
    const auto resolved_storaged = interface_cast<IStoraged>(binder);
    if (resolved_storaged == nullptr) {
        SetError(error, error_size, "storaged Binder has the wrong interface");
        return -EPROTO;
    }

    sp<IBinder> stale_binder;
    sp<IBinder::DeathRecipient> stale_death_recipient;
    sp<StorageStoragedDeathRecipient> death_recipient;
    uint64_t lease_generation = 0;
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        if (stopped_.load(std::memory_order_relaxed)) {
            return -ESHUTDOWN;
        }
        if (active_storaged_ != nullptr &&
            active_storaged_death_recipient_ != nullptr && active_storaged_lease_generation_ != 0) {
            *connected_generation = active_storaged_lease_generation_;
            return 0;
        }

        lease_generation = NextStoragedLeaseGenerationLocked();
        if (lease_generation == 0) {
            SetError(error, error_size, "storaged Binder lease generation is exhausted");
            return -EOVERFLOW;
        }
        death_recipient =
                new (std::nothrow) StorageStoragedDeathRecipient(wp<StorageVoldObserverState>(this),
                                                                 lease_generation);
        if (death_recipient == nullptr) {
            SetError(error, error_size, "cannot allocate storaged Binder death recipient");
            return -ENOMEM;
        }

        stale_binder = active_storaged_binder_;
        stale_death_recipient = active_storaged_death_recipient_;
        active_storaged_binder_ = binder;
        active_storaged_death_recipient_ = death_recipient;
        active_storaged_lease_generation_ = lease_generation;
    }
    if (stale_binder != nullptr && stale_death_recipient != nullptr) {
        (void)stale_binder->unlinkToDeath(stale_death_recipient);
    }
    const android::status_t death_status = binder->linkToDeath(death_recipient);
    if (death_status != android::OK) {
        (void)ClearStoragedLeaseIfCurrent(lease_generation);
        SetError(error, error_size,
                 StringPrintf("cannot link storaged death recipient: %d", death_status));
        return death_status < 0 ? death_status : -EIO;
    }
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        if (active_storaged_lease_generation_ == lease_generation &&
            !stopped_.load(std::memory_order_acquire)) {
            // As in connectStoraged, publish mStoraged only after linkToDeath succeeds.
            active_storaged_ = resolved_storaged;
            *connected_generation = lease_generation;
            return 0;
        }
    }
    (void)binder->unlinkToDeath(death_recipient);
    SetError(error, error_size, "storaged Binder lease was replaced before use");
    return -ESTALE;
}

bool StorageVoldObserverState::ClearActiveIfCurrent(uint64_t generation) {
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        if (active_generation_ != generation) return false;
        active_binder_.clear();
        active_listener_.clear();
        active_death_recipient_.clear();
        active_generation_ = 0;
    }
    return true;
}

bool StorageVoldObserverState::ClearStoragedLeaseIfCurrent(uint64_t storaged_lease_generation) {
    std::lock_guard<std::mutex> guard(state_mutex_);
    if (active_storaged_lease_generation_ != storaged_lease_generation) {
        return false;
    }
    active_storaged_binder_.clear();
    active_storaged_.clear();
    active_storaged_death_recipient_.clear();
    active_storaged_lease_generation_ = 0;
    return true;
}

void StorageVoldObserverState::Emit(NativeStorageVoldEvent event) {
    NativeStorageVoldEventCallback callback;
    NativeStorageVoldContextRef release_context;
    void* context;
    {
        std::lock_guard<std::mutex> guard(callback_mutex_);
        if (stopped_.load(std::memory_order_acquire) || callback_ == nullptr) return;
        callback = callback_;
        context = callback_context_;
        release_context = release_context_;
        retain_context_(context);
    }
    // Binder death reconnects inline and can synchronously reenter this bridge. No bridge
    // mutex may span the owner callback. The retained Rust reference also permits shutdown
    // from the last owner reference released by a callback, without waiting on itself.
    callback(context, &event);
    release_context(context);
}

void StorageVoldObserverState::EmitProtocolError(uint64_t generation) {
    NativeStorageVoldEvent event{};
    event.connection_generation = generation;
    event.kind = NATIVE_STORAGE_VOLD_EVENT_PROTOCOL_ERROR;
    Emit(event);
}

void StorageVoldObserverState::EmitVolumeEvent(uint64_t generation, int32_t kind,
                                               const std::string& volume_id, int32_t volume_type,
                                               int32_t volume_state, int32_t mount_user_id,
                                               const std::string& fs_uuid,
                                               const std::string& path,
                                               const std::string& disk_id,
                                               const std::string& part_guid,
                                               const std::string& fs_type,
                                               const std::string& fs_label) {
    NativeStorageVoldEvent event{};
    event.connection_generation = generation;
    event.kind = kind;
    event.volume_type = volume_type;
    event.volume_state = volume_state;
    event.mount_user_id = mount_user_id;
    if (volume_id.empty() ||
        !CopyVoldEventString(volume_id, event.volume_id, sizeof(event.volume_id)) ||
        !CopyVoldEventString(fs_uuid, event.fs_uuid, sizeof(event.fs_uuid)) ||
        !CopyVoldEventString(path, event.path, sizeof(event.path)) ||
        !CopyVoldEventString(disk_id, event.disk_id, sizeof(event.disk_id)) ||
        !CopyVoldEventString(part_guid, event.part_guid, sizeof(event.part_guid)) ||
        !CopyVoldEventString(fs_type, event.fs_type, sizeof(event.fs_type)) ||
        !CopyVoldEventString(fs_label, event.fs_label, sizeof(event.fs_label))) {
        EmitProtocolError(generation);
        return;
    }
    Emit(event);
}

void StorageVoldObserverState::OnDiskEvent(uint64_t generation, int32_t kind,
                                           const std::string& disk_id, int32_t flags,
                                           int64_t size, const std::string& label,
                                           const std::string& sys_path) {
    NativeStorageVoldEvent event{};
    event.connection_generation = generation;
    event.kind = kind;
    event.disk_flags = flags;
    event.disk_size = size;
    if (!CopyVoldEventString(disk_id, event.disk_id, sizeof(event.disk_id)) ||
        !CopyVoldEventString(label, event.disk_label, sizeof(event.disk_label)) ||
        !CopyVoldEventString(sys_path, event.path, sizeof(event.path))) {
        EmitProtocolError(generation);
        return;
    }
    Emit(event);
}

void StorageVoldObserverState::OnVoldDied(uint64_t generation) {
    if (!ClearActiveIfCurrent(generation)) return;
    NativeStorageVoldEvent event{};
    event.connection_generation = generation;
    event.kind = NATIVE_STORAGE_VOLD_EVENT_DIED;
    Emit(event);
}

void StorageVoldObserverState::OnStoragedDied(uint64_t storaged_lease_generation) {
    if (!ClearStoragedLeaseIfCurrent(storaged_lease_generation)) return;
    NativeStorageVoldEvent event{};
    event.connection_generation = storaged_lease_generation;
    event.kind = NATIVE_STORAGE_VOLD_EVENT_STORAGED_DIED;
    Emit(event);
}

void StorageVoldObserverState::OnVolumeCreated(uint64_t generation, const std::string& volume_id,
                                               int32_t volume_type, const std::string& disk_id,
                                               const std::string& part_guid, int32_t mount_user_id) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_CREATED, volume_id, volume_type, 0,
                    mount_user_id, std::string(), std::string(), disk_id, part_guid);
}

void StorageVoldObserverState::OnVolumeStateChanged(uint64_t generation,
                                                    const std::string& volume_id,
                                                    int32_t volume_state) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_STATE_CHANGED, volume_id, 0,
                    volume_state, 0, std::string(), std::string());
}

void StorageVoldObserverState::OnVolumeMetadataChanged(uint64_t generation,
                                                       const std::string& volume_id,
                                                       const std::string& fs_type,
                                                       const std::string& fs_uuid,
                                                       const std::string& fs_label) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_METADATA_CHANGED, volume_id, 0, 0,
                    0, fs_uuid, std::string(), std::string(), std::string(), fs_type, fs_label);
}

void StorageVoldObserverState::OnVolumePathChanged(uint64_t generation,
                                                   const std::string& volume_id,
                                                   const std::string& path) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_PATH_CHANGED, volume_id, 0, 0, 0,
                    std::string(), path);
}

void StorageVoldObserverState::OnVolumeInternalPathChanged(uint64_t generation,
                                                           const std::string& volume_id,
                                                           const std::string& path) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_INTERNAL_PATH_CHANGED, volume_id,
                    0, 0, 0, std::string(), path);
}

void StorageVoldObserverState::OnVolumeDestroyed(uint64_t generation,
                                                 const std::string& volume_id) {
    EmitVolumeEvent(generation, NATIVE_STORAGE_VOLD_EVENT_VOLUME_DESTROYED, volume_id, 0, 0, 0,
                    std::string(), std::string());
}

int32_t StorageVoldObserverState::Reset(uint64_t generation, char* error, size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->reset();
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during reset");
        return -ESTALE;
    }
    return 0;
}

int32_t StorageVoldObserverState::GetUnlockedUsers(uint64_t generation,
                                                   NativeStorageVoldReplay* replay, char* error,
                                                   size_t error_size) {
    if (replay == nullptr) {
        SetError(error, error_size, "missing vold unlocked-user replay output");
        return -EINVAL;
    }
    *replay = {};
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;

    std::vector<int32_t> unlocked_users;
    const Status status = vold->getUnlockedUsers(&unlocked_users);
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold connection generation became stale during key query");
        return -ESTALE;
    }
    if (!unlocked_users.empty()) {
        const size_t bytes = unlocked_users.size() * sizeof(int32_t);
        if (bytes / sizeof(int32_t) != unlocked_users.size()) {
            SetError(error, error_size, "vold returned too many unlocked users");
            return -EOVERFLOW;
        }
        replay->unlocked_users = new (std::nothrow) int32_t[unlocked_users.size()];
        if (replay->unlocked_users == nullptr) {
            SetError(error, error_size, "cannot allocate vold unlocked-user query result");
            return -ENOMEM;
        }
        std::copy(unlocked_users.begin(), unlocked_users.end(), replay->unlocked_users);
        replay->unlocked_user_count = unlocked_users.size();
    }
    if (!IsActiveGeneration(generation)) {
        delete[] replay->unlocked_users;
        *replay = {};
        SetError(error, error_size, "vold connection generation died after key query");
        return -ESTALE;
    }
    replay->connection_generation = generation;
    return 0;
}

int32_t StorageVoldObserverState::OnUserAdded(uint64_t generation, int32_t user_id,
                                              int32_t user_serial,
                                              int32_t shares_storage_with_user_id, char* error,
                                              size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->onUserAdded(user_id, user_serial, shares_storage_with_user_id);
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during onUserAdded");
        return -ESTALE;
    }
    return 0;
}

int32_t StorageVoldObserverState::OnUserStarted(uint64_t generation, int32_t user_id,
                                                int32_t* binder_exception, char* error,
                                                size_t error_size) {
    sp<IVold> vold;
    if (generation == 0) {
        // Lifecycle.onUnlockUser reads the original nullable mVold field, not a
        // derived replay/generation readiness gate. Retain the exact Binder over IPC.
        std::lock_guard<std::mutex> guard(state_mutex_);
        vold = interface_cast<IVold>(active_binder_);
    } else {
        vold = VoldForActiveGeneration(generation, error, error_size);
        if (vold == nullptr) return -ESTALE;
    }
    if (vold == nullptr) {
        *binder_exception = 1;
        return TranslateStatus(Status::fromExceptionCode(Status::EX_NULL_POINTER), error, error_size);
    }
    const Status status = vold->onUserStarted(user_id);
    if (!status.isOk()) {
        *binder_exception = status.transactionError() == android::NO_MEMORY ? 2 : 1;
        return TranslateStatus(status, error, error_size);
    }
    if (generation != 0 && !IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during onUserStarted");
        return -ESTALE;
    }
    return 0;
}

sp<IBinder> StorageVoldObserverState::MonitorBinder() const {
    std::lock_guard<std::mutex> guard(state_mutex_);
    return active_binder_;
}

Status StorageVoldObserverState::Checkpoint(int32_t operation, int32_t tries,
                                            const char* message, bool retry, bool* result) {
    // The original mVold field, not a fresh ServiceManager lookup. Drop the owner lock before IPC;
    // do not clear caller identity, retry, or replace the Binder's returned exception.
    sp<IVold> vold;
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        vold = interface_cast<IVold>(active_binder_);
    }
    if (vold == nullptr) return Status::fromExceptionCode(Status::EX_NULL_POINTER);
    switch (operation) {
        case 83: return vold->commitChanges();
        case 84: return vold->supportsCheckpoint(result);
        case 85: return vold->startCheckpoint(tries);
        case 86: return vold->needsCheckpoint(result);
        case 87: return vold->abortChanges(message, retry);
        default: return Status::fromStatusT(android::BAD_VALUE);
    }
}

int32_t StorageVoldObserverState::CreateUserKey(uint64_t generation, int32_t user_id,
                                                int32_t user_serial, bool ephemeral, char* error,
                                                size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->createUserKey(user_id, user_serial, ephemeral);
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during createUserKey");
        return -ESTALE;
    }
    return 0;
}

Status StorageVoldObserverState::UnlockUserKey(uint64_t generation, int32_t user_id,
                                              int32_t user_serial, const uint8_t* secret_hex,
                                              size_t secret_hex_len) {
    if (secret_hex == nullptr && secret_hex_len != 0) {
        return Status::fromStatusT(android::BAD_VALUE);
    }
    char error[128] = {};
    const auto vold = VoldForActiveGeneration(generation, error, sizeof(error));
    if (vold == nullptr) return Status::fromStatusT(android::DEAD_OBJECT);
    std::string secret(secret_hex_len == 0 ? "" : reinterpret_cast<const char*>(secret_hex),
                       secret_hex_len);
    const Status status = vold->unlockUserKey(user_id, user_serial, secret);
    if (!secret.empty()) memset_explicit(secret.data(), 0, secret.size());
    if (!status.isOk()) return status;
    return IsActiveGeneration(generation) ? Status::ok()
                                          : Status::fromStatusT(android::DEAD_OBJECT);
}

Status StorageVoldObserverState::SetUserKeyProtection(uint64_t generation, int32_t user_id,
                                                      const uint8_t* secret_hex,
                                                      size_t secret_hex_len) {
    if (secret_hex == nullptr && secret_hex_len != 0) {
        return Status::fromStatusT(android::BAD_VALUE);
    }
    char error[128] = {};
    const auto vold = VoldForActiveGeneration(generation, error, sizeof(error));
    if (vold == nullptr) return Status::fromStatusT(android::DEAD_OBJECT);
    std::string secret(secret_hex_len == 0 ? "" : reinterpret_cast<const char*>(secret_hex),
                       secret_hex_len);
    const Status status = vold->setUserKeyProtection(user_id, secret);
    if (!secret.empty()) memset_explicit(secret.data(), 0, secret.size());
    if (!status.isOk()) return status;
    return IsActiveGeneration(generation) ? Status::ok()
                                          : Status::fromStatusT(android::DEAD_OBJECT);
}

int32_t StorageVoldObserverState::DestroyUserKey(uint64_t generation, int32_t user_id,
                                                 bool* key_unavailable, char* error,
                                                 size_t error_size) {
    if (key_unavailable == nullptr) {
        SetError(error, error_size, "missing destroyUserKey classification output");
        return -EINVAL;
    }
    *key_unavailable = false;
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->destroyUserKey(user_id);
    if (!status.isOk()) {
        // API-34 VoldNativeService uses translateBool(), whose false result is deliberately a
        // service-specific exception with code zero. This is the only raw IVold signal for the
        // partially-created/no-key case caught by UserManagerService's IllegalStateException
        // branch. Transport, security and all non-zero service errors remain ordinary failures.
        *key_unavailable = status.exceptionCode() == Status::EX_SERVICE_SPECIFIC &&
                status.serviceSpecificErrorCode() == 0;
        return TranslateStatus(status, error, error_size);
    }
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during destroyUserKey");
        return -ESTALE;
    }
    return 0;
}

int32_t StorageVoldObserverState::PrepareUserStorage(uint64_t generation, const char* volume_uuid,
                                                     int32_t user_id, int32_t user_serial,
                                                     int32_t storage_flags,
                                                     int32_t* binder_exception, char* error,
                                                     size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->prepareUserStorage(OptionalString(volume_uuid), user_id,
                                                   user_serial, storage_flags);
    if (!status.isOk()) {
        // Binder's original transport NO_MEMORY is OutOfMemoryError, outside catch(Exception).
        *binder_exception = status.transactionError() == android::NO_MEMORY ? 2 : 1;
        return TranslateStatus(status, error, error_size);
    }
    // This synchronous transaction's original result remains valid if mVold changes afterwards.
    // Do not turn successful preparation into a new exception and destructive User recovery.
    return 0;
}

int32_t StorageVoldObserverState::DestroyUserStorage(uint64_t generation, const char* volume_uuid,
                                                     int32_t user_id, int32_t storage_flags,
                                                     int32_t* binder_exception,
                                                     char* error, size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status =
            vold->destroyUserStorage(OptionalString(volume_uuid), user_id, storage_flags);
    if (!status.isOk()) {
        *binder_exception = status.transactionError() == android::NO_MEMORY ? 2 : 1;
        return TranslateStatus(status, error, error_size);
    }
    return 0;
}

int32_t StorageVoldObserverState::Mount(uint64_t generation, const char* volume_id,
        int32_t flags, int32_t user_id, AIBinder* original_callback,
        char* error, size_t error_size) {
    if (volume_id == nullptr || original_callback == nullptr) {
        SetError(error, error_size, "invalid Storage mount callback");
        return -EINVAL;
    }
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    // The original declaring Rust Stub owns dispatch and failures. This is only the mature
    // AIBinder/IBinder view conversion, with one peer held through the synchronous mount.
    const auto callback = android::interface_cast<android::os::IVoldMountCallback>(
            AIBinder_toPlatformBinder(original_callback));
    const Status status = vold->mount(std::string(volume_id), flags, user_id, callback);
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during mount");
        return -ESTALE;
    }
    return 0;
}

int32_t StorageVoldObserverState::Unmount(uint64_t generation, const char* session_id, char* error,
                                          size_t error_size) {
    if (session_id == nullptr || session_id[0] == '\0') {
        SetError(error, error_size, "invalid StorageSessionController session ID");
        return -EINVAL;
    }
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->unmount(std::string(session_id));
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold died during StorageSessionController unmount");
        return -ESTALE;
    }
    return 0;
}

int32_t StorageVoldObserverState::OnSecureKeyguardStateChanged(
        uint64_t generation, bool showing, char* error, size_t error_size) {
    const auto vold = VoldForActiveGeneration(generation, error, error_size);
    if (vold == nullptr) return -ESTALE;
    const Status status = vold->onSecureKeyguardStateChanged(showing);
    if (!status.isOk()) return TranslateStatus(status, error, error_size);
    if (!IsActiveGeneration(generation)) return -ESTALE;
    return 0;
}

int32_t StorageVoldObserverState::StoragedOnUserStarted(
        uint64_t generation, int32_t user_id, NativeStorageStoragedUserStartedReceipt* receipt,
        int32_t* binder_exception, char* error, size_t error_size) {
    if (receipt == nullptr) {
        SetError(error, error_size, "missing storaged onUserStarted receipt");
        return -EINVAL;
    }
    *receipt = {};
    sp<IStoraged> storaged;
    uint64_t storaged_lease_generation = 0;
    if (generation == 0) {
        std::lock_guard<std::mutex> guard(state_mutex_);
        storaged = active_storaged_;
        storaged_lease_generation = active_storaged_lease_generation_;
    } else {
        const int32_t lease_status = StoragedForActiveGeneration(generation, &storaged,
                &storaged_lease_generation, error, error_size);
        if (lease_status != 0) return lease_status;
    }
    if (storaged == nullptr) {
        *binder_exception = 1;
        return TranslateStatus(Status::fromExceptionCode(Status::EX_NULL_POINTER), error, error_size);
    }
    const Status status = storaged->onUserStarted(user_id);
    if (!status.isOk()) {
        *binder_exception = status.transactionError() == android::NO_MEMORY ? 2 : 1;
        return TranslateStatus(status, error, error_size);
    }
    if (generation != 0 && !IsStoragedReceiptCurrent(generation, storaged_lease_generation)) {
        SetError(error, error_size, "storaged Binder lease died during onUserStarted");
        return -ESTALE;
    }
    receipt->connection_generation = generation;
    receipt->storaged_lease_generation = storaged_lease_generation;
    return 0;
}

int32_t StorageVoldObserverState::Connect(uint64_t* connected_generation, char* error,
                                          size_t error_size) {
    if (connected_generation == nullptr) {
        SetError(error, error_size, "missing vold connection output");
        return -EINVAL;
    }
    *connected_generation = 0;
    if (stopped_.load(std::memory_order_acquire)) {
        SetError(error, error_size, "vold observer is stopped");
        return -ESHUTDOWN;
    }
    const auto service_manager = defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error, error_size, "default Binder service manager is unavailable");
        return -ENODEV;
    }
    // API-34 ServiceManagerProxy.getService delegates to checkService. Do not use the
    // native shim's five-second polling getService or add service-registration callbacks.
    const auto binder = service_manager->checkService(String16("vold"));
    if (binder == nullptr) {
        SetError(error, error_size, "vold Binder service is unavailable");
        return -ENODEV;
    }
    const auto vold = interface_cast<IVold>(binder);
    if (vold == nullptr) {
        SetError(error, error_size, "vold Binder has the wrong interface");
        return -EPROTO;
    }

    uint64_t generation = 0;
    sp<StorageVoldListener> listener;
    sp<StorageVoldDeathRecipient> death_recipient;
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        if (stopped_.load(std::memory_order_acquire)) {
            SetError(error, error_size, "vold observer is stopped");
            return -ESHUTDOWN;
        }
        if (active_generation_ != 0) {
            SetError(error, error_size, "vold observer already has an active connection");
            return -EALREADY;
        }
        generation = NextGenerationLocked();
        if (generation == 0) {
            SetError(error, error_size, "vold connection generation is exhausted");
            return -EOVERFLOW;
        }
        listener = new (std::nothrow)
                StorageVoldListener(wp<StorageVoldObserverState>(this), generation);
        death_recipient = new (std::nothrow)
                StorageVoldDeathRecipient(wp<StorageVoldObserverState>(this), generation);
        if (listener == nullptr || death_recipient == nullptr) {
            SetError(error, error_size, "cannot allocate vold Binder callback");
            return -ENOMEM;
        }
        active_binder_ = binder;
        active_listener_ = listener;
        active_death_recipient_ = death_recipient;
        active_generation_ = generation;
    }

    const android::status_t death_status = binder->linkToDeath(death_recipient);
    if (death_status != android::OK) {
        ClearActiveIfCurrent(generation);
        SetError(error, error_size,
                 StringPrintf("cannot link vold death recipient: %d", death_status));
        return death_status < 0 ? death_status : -EIO;
    }
    // Publish the death-linked transport lease to the Rust owner before the first listener
    // callback can arrive. No C++ state lock is held while Rust takes its owner lock.
    NativeStorageVoldEvent acquired{};
    acquired.connection_generation = generation;
    acquired.kind = NATIVE_STORAGE_VOLD_EVENT_CONNECTION_ACQUIRED;
    Emit(acquired);
    // Return the acquired lease identity even on failure, so a late result cannot invalidate
    // a different connection established after Binder death. The caller releases all outputs.
    *connected_generation = generation;
    if (!IsActiveGeneration(generation)) {
        SetError(error, error_size, "vold lease ended before listener registration");
        return -EPIPE;
    }
    const Status listener_status = vold->setListener(listener);
    if (!listener_status.isOk()) {
        ClearActiveIfCurrent(generation);
        (void)binder->unlinkToDeath(death_recipient);
        return TranslateStatus(listener_status, error, error_size);
    }
    // restoreLocalUnlockedUsers is a separate owner operation. Its failure is diagnostic and
    // must not tear down this successfully registered IVold connection.
    return 0;
}

void StorageVoldObserverState::Stop() {
    if (stopped_.exchange(true, std::memory_order_acq_rel)) return;
    sp<IBinder> binder;
    sp<IBinder::DeathRecipient> death_recipient;
    sp<IBinder> storaged_binder;
    sp<IBinder::DeathRecipient> storaged_death_recipient;
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        binder = active_binder_;
        death_recipient = active_death_recipient_;
        storaged_binder = active_storaged_binder_;
        storaged_death_recipient = active_storaged_death_recipient_;
        active_binder_.clear();
        active_listener_.clear();
        active_death_recipient_.clear();
        active_generation_ = 0;
        active_storaged_binder_.clear();
        active_storaged_.clear();
        active_storaged_death_recipient_.clear();
        active_storaged_lease_generation_ = 0;
    }
    if (binder != nullptr && death_recipient != nullptr) {
        (void)binder->unlinkToDeath(death_recipient);
    }
    if (storaged_binder != nullptr && storaged_death_recipient != nullptr) {
        (void)storaged_binder->unlinkToDeath(storaged_death_recipient);
    }
    std::lock_guard<std::mutex> guard(callback_mutex_);
    callback_ = nullptr;
    callback_context_ = nullptr;
}

void StorageVoldObserverState::Disconnect(uint64_t generation) {
    sp<IBinder> binder;
    sp<IBinder::DeathRecipient> death_recipient;
    {
        std::lock_guard<std::mutex> guard(state_mutex_);
        if (generation == 0 || active_generation_ != generation) return;
        binder = active_binder_;
        death_recipient = active_death_recipient_;
        active_binder_.clear();
        active_listener_.clear();
        active_death_recipient_.clear();
        active_generation_ = 0;
    }
    if (binder != nullptr && death_recipient != nullptr) {
        (void)binder->unlinkToDeath(death_recipient);
    }
}

} // namespace

struct NativeStorageStageFileBridge {
    sp<PackageInstallerFileBridgeState> state;
};

struct NativeStorageVoldObserver {
    sp<StorageVoldObserverState> state;
};

extern "C" int32_t native_storage_vold_read_device_initial_sdk(int32_t* device_initial_sdk,
                                                               char* error, size_t error_size) {
    if (device_initial_sdk == nullptr) {
        SetError(error, error_size, "missing Storage device-initial-SDK output");
        return -EINVAL;
    }
    // This is Build.VERSION.DEVICE_INITIAL_SDK_INT's Android-14 backing property.  Its zero
    // default is SystemProperties.getInt's documented result for a missing or malformed value;
    // it never represents a migration or FUSE readiness fact.
    *device_initial_sdk = android::base::GetIntProperty<int32_t>("ro.product.first_api_level", 0);
    return 0;
}

extern "C" int32_t native_storage_vold_observer_create(NativeStorageVoldEventCallback callback,
                                                       void* callback_context,
                                                       NativeStorageVoldContextRef retain_context,
                                                       NativeStorageVoldContextRef release_context,
                                                       NativeStorageVoldObserver** observer,
                                                       char* error, size_t error_size) {
    if (callback == nullptr || observer == nullptr || callback_context == nullptr ||
        retain_context == nullptr || release_context == nullptr) {
        SetError(error, error_size, "invalid vold observer creation arguments");
        return -EINVAL;
    }
    *observer = nullptr;
    sp<StorageVoldObserverState> state =
            new (std::nothrow) StorageVoldObserverState(callback, callback_context,
                                                       retain_context, release_context);
    if (state == nullptr) {
        SetError(error, error_size, "cannot allocate vold observer state");
        return -ENOMEM;
    }
    auto* result = new (std::nothrow) NativeStorageVoldObserver{state};
    if (result == nullptr) {
        state->Stop();
        SetError(error, error_size, "cannot allocate vold observer handle");
        return -ENOMEM;
    }
    *observer = result;
    return 0;
}

// ABI-INTEROP: AIBinder_fromPlatformBinder
// Same-IVold Binder lifetime.
// Rust replaces the original Java IVold proxy; this seam only projects the SAME mature
// C++ Binder lifetime. The Framework's existing proxy owns transaction/exception semantics.
extern "C" void* native_storage_vold_observer_monitor_binder(NativeStorageVoldObserver* observer) {
    if (observer == nullptr || observer->state == nullptr) return nullptr;
    const auto binder = observer->state->MonitorBinder();
    // No observer state_mutex_ is held while creating/retiring the NDK wrapper or running IPC.
    return binder == nullptr ? nullptr : AIBinder_fromPlatformBinder(binder);
}

extern "C" int32_t native_storage_vold_observer_connect(NativeStorageVoldObserver* observer,
                                                        uint64_t* connected_generation,
                                                        char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->Connect(connected_generation, error, error_size);
}

extern "C" int32_t native_storage_vold_secure_keyguard_state_changed(
        NativeStorageVoldObserver* observer, uint64_t generation, int32_t showing,
        char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) return -EINVAL;
    return observer->state->OnSecureKeyguardStateChanged(generation, showing != 0, error, error_size);
}

extern "C" int32_t native_storage_storaged_connect(NativeStorageVoldObserver* observer,
                                                   uint64_t* lease_generation,
                                                   char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) return -EINVAL;
    return observer->state->ConnectStoraged(lease_generation, error, error_size);
}

extern "C" int32_t native_storage_read_file_encrypted(int32_t* file_encrypted, char* error,
                                                      size_t error_size) {
    if (file_encrypted == nullptr) {
        SetError(error, error_size, "missing Storage file-encryption output");
        return -EINVAL;
    }
    // RoSystemProperties first requires CRYPTO_STATE=ENCRYPTED, then
    // StorageManager.isFileEncrypted() requires CRYPTO_TYPE=FILE. The generated sysprop enum
    // defaults are UNSUPPORTED/NONE, so absent or unknown values are false rather than errors.
    *file_encrypted = android::base::GetProperty("ro.crypto.state", "") == "encrypted" &&
                    android::base::GetProperty("ro.crypto.type", "") == "file"
            ? 1
            : 0;
    return 0;
}

extern "C" int32_t native_storage_vold_observer_get_unlocked_users(
        NativeStorageVoldObserver* observer, uint64_t connection_generation,
        NativeStorageVoldReplay* replay, char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr || replay == nullptr) {
        SetError(error, error_size, "invalid vold unlocked-user query");
        return -EINVAL;
    }
    return observer->state->GetUnlockedUsers(connection_generation, replay, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_reset(NativeStorageVoldObserver* observer,
                                                      uint64_t connection_generation, char* error,
                                                      size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->Reset(connection_generation, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_on_user_added(NativeStorageVoldObserver* observer,
                                                              uint64_t connection_generation,
                                                              int32_t user_id, int32_t user_serial,
                                                              int32_t shares_storage_with_user_id,
                                                              char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->OnUserAdded(connection_generation, user_id, user_serial,
                                        shares_storage_with_user_id, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_on_user_started(NativeStorageVoldObserver* observer,
                                                                uint64_t connection_generation,
                                                                int32_t user_id,
                                                                int32_t* binder_exception, char* error,
                                                                size_t error_size) {
    if (binder_exception != nullptr) *binder_exception = 0;
    if (observer == nullptr || observer->state == nullptr || binder_exception == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->OnUserStarted(connection_generation, user_id, binder_exception, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_checkpoint(
        NativeStorageVoldObserver* observer, int32_t operation, int32_t tries,
        const char* message, int32_t retry, void* context,
        void (*receive)(void*, const uint8_t*, size_t)) {
    if (observer == nullptr || observer->state == nullptr || receive == nullptr || message == nullptr)
        return android::BAD_VALUE;
    bool result = false;
    const Status status = observer->state->Checkpoint(operation, tries, message, retry != 0, &result);
    // Reuse libbinder's original Status codec, preserving exception/transport/service-specific
    // errors and message. This is an in-process value handoff, not another RPC or Binder owner.
    android::Parcel parcel;
    auto error = status.writeToParcel(&parcel);
    if (error != android::OK) return error;
    if (status.isOk() && (operation == 84 || operation == 86)) {
        error = parcel.writeBool(result);
        if (error != android::OK) return error;
    }
    receive(context, parcel.data(), parcel.dataSize());
    return android::OK;
}

extern "C" int32_t native_storage_vold_observer_create_user_key(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        int32_t user_serial, int32_t ephemeral, char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->CreateUserKey(connection_generation, user_id, user_serial,
                                          ephemeral != 0, error, error_size);
}

static int32_t ReturnUserKeyStatus(const Status& status, void* context,
                                   void (*receive)(void*, const uint8_t*, size_t)) {
    android::Parcel parcel;
    const auto error = status.writeToParcel(&parcel);
    if (error != android::OK) return error;
    receive(context, parcel.data(), parcel.dataSize());
    return android::OK;
}

extern "C" int32_t native_storage_vold_observer_unlock_user_key(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        int32_t user_serial, const uint8_t* secret_hex, size_t secret_hex_len, void* context,
        void (*receive)(void*, const uint8_t*, size_t)) {
    if (observer == nullptr || observer->state == nullptr || receive == nullptr) {
        return android::BAD_VALUE;
    }
    return ReturnUserKeyStatus(observer->state->UnlockUserKey(connection_generation, user_id,
                              user_serial, secret_hex, secret_hex_len), context, receive);
}

// API: M:android.os.storage.IStorageManager#setUserKeyProtection(int,byte[])
extern "C" int32_t native_storage_vold_observer_set_user_key_protection(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        const uint8_t* secret_hex, size_t secret_hex_len, void* context,
        void (*receive)(void*, const uint8_t*, size_t)) {
    if (observer == nullptr || observer->state == nullptr || receive == nullptr) {
        return android::BAD_VALUE;
    }
    return ReturnUserKeyStatus(observer->state->SetUserKeyProtection(connection_generation,
                              user_id, secret_hex, secret_hex_len), context, receive);
}

extern "C" int32_t native_storage_vold_observer_destroy_user_key(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        int32_t* key_unavailable, char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr || key_unavailable == nullptr) {
        SetError(error, error_size, "invalid vold destroyUserKey request");
        return -EINVAL;
    }
    bool unavailable = false;
    const int32_t status = observer->state->DestroyUserKey(connection_generation, user_id,
                                                           &unavailable, error, error_size);
    *key_unavailable = unavailable ? 1 : 0;
    return status;
}

extern "C" int32_t native_storage_vold_observer_prepare_user_storage(
        NativeStorageVoldObserver* observer, uint64_t connection_generation,
        const char* volume_uuid, int32_t user_id, int32_t user_serial, int32_t storage_flags,
        int32_t* binder_exception, char* error, size_t error_size) {
    *binder_exception = 0;
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->PrepareUserStorage(connection_generation, volume_uuid, user_id,
                                               user_serial, storage_flags, binder_exception,
                                               error, error_size);
}

extern "C" int32_t native_storage_vold_observer_destroy_user_storage(
        NativeStorageVoldObserver* observer, uint64_t connection_generation,
        const char* volume_uuid, int32_t user_id, int32_t storage_flags,
        int32_t* binder_exception, char* error,
        size_t error_size) {
    *binder_exception = 0;
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->DestroyUserStorage(connection_generation, volume_uuid, user_id,
                                               storage_flags, binder_exception, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_mount(NativeStorageVoldObserver* observer,
        uint64_t generation, const char* volume_id, int32_t flags, int32_t user_id,
        AIBinder* callback, char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->Mount(generation, volume_id, flags, user_id, callback,
                                   error, error_size);
}

extern "C" int32_t native_storage_vold_observer_unmount(NativeStorageVoldObserver* observer,
                                                        uint64_t connection_generation,
                                                        const char* session_id, char* error,
                                                        size_t error_size) {
    if (observer == nullptr || observer->state == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->Unmount(connection_generation, session_id, error, error_size);
}

extern "C" int32_t native_storage_vold_observer_storaged_on_user_started(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        NativeStorageStoragedUserStartedReceipt* receipt, int32_t* binder_exception,
        char* error, size_t error_size) {
    if (binder_exception != nullptr) *binder_exception = 0;
    if (observer == nullptr || observer->state == nullptr || binder_exception == nullptr) {
        SetError(error, error_size, "invalid vold observer");
        return -EINVAL;
    }
    return observer->state->StoragedOnUserStarted(connection_generation, user_id, receipt,
                                                  binder_exception, error,
                                                  error_size);
}

extern "C" int32_t native_storage_vold_observer_is_current_generation(
        NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t* current,
        char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr || current == nullptr) {
        SetError(error, error_size, "invalid vold observer currentness request");
        return -EINVAL;
    }
    *current = observer->state->IsCurrentGeneration(connection_generation) ? 1 : 0;
    return 0;
}

extern "C" int32_t native_storage_vold_observer_storaged_receipt_is_current(
        NativeStorageVoldObserver* observer, uint64_t connection_generation,
        uint64_t storaged_lease_generation, int32_t* current, char* error, size_t error_size) {
    if (observer == nullptr || observer->state == nullptr || current == nullptr) {
        SetError(error, error_size, "invalid storaged receipt currentness request");
        return -EINVAL;
    }
    *current = observer->state->IsStoragedReceiptCurrentForGeneration(connection_generation,
                                                                      storaged_lease_generation)
            ? 1
            : 0;
    return 0;
}

extern "C" void native_storage_vold_observer_disconnect(NativeStorageVoldObserver* observer,
                                                        uint64_t connection_generation) {
    if (observer == nullptr || observer->state == nullptr) return;
    observer->state->Disconnect(connection_generation);
}

extern "C" void native_storage_vold_observer_release_replay(NativeStorageVoldReplay* replay) {
    if (replay == nullptr) return;
    delete[] replay->unlocked_users;
    *replay = {};
}

extern "C" void native_storage_vold_observer_destroy(NativeStorageVoldObserver* observer) {
    if (observer == nullptr) return;
    if (observer->state != nullptr) observer->state->Stop();
    delete observer;
}

extern "C" int32_t native_storage_verify_application_bind_app_data_paths(
        const char* credential_protected_path, const char* device_protected_path,
        uint32_t expected_uid, uint64_t expected_ce_inode, int32_t verify_credential_protected,
        NativeStorageApplicationBindPathMetadata* credential_protected_metadata,
        NativeStorageApplicationBindPathMetadata* device_protected_metadata, char* error,
        size_t error_size) {
    if (verify_credential_protected != 0) {
        const int32_t ce_status =
                VerifyApplicationBindPath(credential_protected_path, expected_uid,
                                          expected_ce_inode, credential_protected_metadata, error,
                                          error_size);
        if (ce_status != 0) return ce_status;
    }
    return VerifyApplicationBindPath(device_protected_path, expected_uid, 0,
                                     device_protected_metadata, error, error_size);
}

extern "C" int32_t native_storage_verify_application_data_volume_root(const char* data_root,
                                                                      uint64_t* device, char* error,
                                                                      size_t error_size) {
    if (data_root == nullptr || data_root[0] != '/' || device == nullptr) {
        SetError(error, error_size, "invalid application-data volume root");
        return -EINVAL;
    }
    char canonical[PATH_MAX] = {};
    if (realpath(data_root, canonical) == nullptr) {
        return ErrnoStatus("realpath application-data volume root", error, error_size);
    }
    if (std::strcmp(data_root, canonical) != 0) {
        SetError(error, error_size, "application-data volume root is not canonical");
        return -EINVAL;
    }
    const int root_fd =
            TEMP_FAILURE_RETRY(open(data_root, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (root_fd < 0) return ErrnoStatus("open application-data volume root", error, error_size);
    struct stat metadata {};
    const int result = TEMP_FAILURE_RETRY(fstat(root_fd, &metadata));
    const int saved_errno = errno;
    close(root_fd);
    if (result != 0) {
        errno = saved_errno;
        return ErrnoStatus("stat application-data volume root", error, error_size);
    }
    if (!S_ISDIR(metadata.st_mode) || metadata.st_dev == 0) {
        SetError(error, error_size, "application-data volume root metadata is invalid");
        return -EINVAL;
    }
    *device = static_cast<uint64_t>(metadata.st_dev);
    return 0;
}

extern "C" int32_t native_storage_ensure_app_dirs_created(uint32_t user_id,
                                                          const char* package_name,
                                                          uint32_t app_uid, char* error,
                                                          size_t error_size) {
    if (!ValidPackageName(package_name) || app_uid > INT32_MAX || app_uid / 100000 != user_id) {
        SetError(error, error_size, "invalid package name or UID for app storage directory");
        return -EINVAL;
    }
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;

    const std::vector<std::string> paths = {
            StringPrintf("/storage/emulated/%u/Android/obb/%s/", user_id, package_name),
            StringPrintf("/storage/emulated/%u/Android/data/%s/", user_id, package_name),
    };
    return TranslateStatus(vold->ensureAppDirsCreated(paths, static_cast<int32_t>(app_uid)), error,
                           error_size);
}

extern "C" int32_t native_storage_remount_app_storage_dirs(uint32_t uid, int32_t pid,
                                                           const char* const* package_names,
                                                           size_t package_count, char* error,
                                                           size_t error_size) {
    if (uid > INT32_MAX || pid <= 0 || package_names == nullptr || package_count == 0) {
        SetError(error, error_size, "invalid PID or empty package set for storage remount");
        return -EINVAL;
    }
    std::vector<std::string> packages;
    packages.reserve(package_count);
    for (size_t index = 0; index < package_count; ++index) {
        if (!ValidPackageName(package_names[index])) {
            SetError(error, error_size, "invalid package name for storage remount");
            return -EINVAL;
        }
        packages.emplace_back(package_names[index]);
    }

    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    return TranslateStatus(vold->remountAppStorageDirs(static_cast<int32_t>(uid), pid, packages),
                           error, error_size);
}

extern "C" int32_t native_storage_probe_stage_directory(const char* stage_directory,
                                                        uint64_t* device, uint64_t* inode,
                                                        char* error, size_t error_size) {
    if (stage_directory == nullptr || stage_directory[0] != '/' || device == nullptr ||
        inode == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stage directory");
        return -EINVAL;
    }
    const int directory_fd = TEMP_FAILURE_RETRY(
            open(stage_directory, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (directory_fd < 0) return ErrnoStatus("open stage directory", error, error_size);
    struct stat metadata {};
    const int result = TEMP_FAILURE_RETRY(fstat(directory_fd, &metadata));
    const int saved_errno = errno;
    close(directory_fd);
    if (result != 0) {
        errno = saved_errno;
        return ErrnoStatus("stat stage directory", error, error_size);
    }
    *device = static_cast<uint64_t>(metadata.st_dev);
    *inode = static_cast<uint64_t>(metadata.st_ino);
    return 0;
}

extern "C" int32_t native_storage_open_stage_file(const char* stage_directory,
                                                  uint64_t expected_device, uint64_t expected_inode,
                                                  const char* name, uint32_t mode, int32_t* file_fd,
                                                  char* error, size_t error_size) {
    if (stage_directory == nullptr || stage_directory[0] != '/' || !ValidExtFilename(name) ||
        expected_inode == 0 || file_fd == nullptr || (mode != 0644 && mode != 0640)) {
        SetError(error, error_size, "invalid PackageInstaller stage write");
        return -EINVAL;
    }
    *file_fd = -1;
    const int directory_fd = TEMP_FAILURE_RETRY(
            open(stage_directory, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    if (directory_fd < 0) return ErrnoStatus("open stage directory", error, error_size);

    struct stat directory_metadata {};
    if (TEMP_FAILURE_RETRY(fstat(directory_fd, &directory_metadata)) != 0) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("stat stage directory", error, error_size);
    }
    if (static_cast<uint64_t>(directory_metadata.st_dev) != expected_device ||
        static_cast<uint64_t>(directory_metadata.st_ino) != expected_inode) {
        close(directory_fd);
        SetError(error, error_size, "PackageInstaller stage directory was replaced");
        return -ESTALE;
    }

    const int target_fd = TEMP_FAILURE_RETRY(
            openat(directory_fd, name, O_CREAT | O_WRONLY | O_CLOEXEC | O_NOFOLLOW, mode));
    const int open_errno = errno;
    close(directory_fd);
    if (target_fd < 0) {
        errno = open_errno;
        return ErrnoStatus("open stage file", error, error_size);
    }
    if (TEMP_FAILURE_RETRY(fchmod(target_fd, mode)) != 0) {
        const int saved_errno = errno;
        close(target_fd);
        errno = saved_errno;
        return ErrnoStatus("chmod stage file", error, error_size);
    }
    *file_fd = target_fd;
    return 0;
}

extern "C" int32_t native_storage_copy_stage_file(int32_t stage_fd, int32_t incoming_fd,
                                                  int64_t offset_bytes, int64_t length_bytes,
                                                  char* error, size_t error_size) {
    if (stage_fd < 0 || incoming_fd < 0 || offset_bytes < 0 || length_bytes < -1) {
        SetError(error, error_size, "invalid DataLoader stage copy arguments");
        return -EINVAL;
    }
    if (TEMP_FAILURE_RETRY(lseek(stage_fd, offset_bytes, SEEK_SET)) < 0) {
        return ErrnoStatus("seek stage file", error, error_size);
    }

    char buffer[64 * 1024];
    int64_t remaining = length_bytes;
    while (remaining != 0) {
        size_t requested = sizeof(buffer);
        if (remaining > 0 && static_cast<uint64_t>(remaining) < requested) {
            requested = static_cast<size_t>(remaining);
        }
        const ssize_t read_count = TEMP_FAILURE_RETRY(read(incoming_fd, buffer, requested));
        if (read_count < 0) return ErrnoStatus("read DataLoader file", error, error_size);
        if (read_count == 0) break;
        ssize_t written = 0;
        while (written < read_count) {
            const ssize_t write_count = TEMP_FAILURE_RETRY(
                    write(stage_fd, buffer + written, static_cast<size_t>(read_count - written)));
            if (write_count < 0) return ErrnoStatus("write stage file", error, error_size);
            if (write_count == 0) {
                SetError(error, error_size, "write stage file made no progress");
                return -EIO;
            }
            written += write_count;
        }
        if (remaining > 0) remaining -= read_count;
    }
    return 0;
}

extern "C" int32_t native_storage_verify_package_installer_stage_root(const char* stage_root,
                                                                      uint64_t* device, char* error,
                                                                      size_t error_size) {
    if (device == nullptr) {
        SetError(error, error_size, "missing PackageInstaller stage root identity output");
        return -EINVAL;
    }
    int root_fd = -1;
    std::string canonical_root;
    const int32_t status =
            OpenCanonicalStageRoot(stage_root, &root_fd, &canonical_root, error, error_size);
    if (status != 0) return status;
    struct stat metadata {};
    const int result = TEMP_FAILURE_RETRY(fstat(root_fd, &metadata));
    const int saved_errno = errno;
    close(root_fd);
    if (result != 0) {
        errno = saved_errno;
        return ErrnoStatus("stat PackageInstaller stage root", error, error_size);
    }
    *device = static_cast<uint64_t>(metadata.st_dev);
    return 0;
}

extern "C" int32_t native_storage_prepare_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name,
        NativeStorageStageDirectoryIdentity* identity, int32_t* created, char* error,
        size_t error_size) {
    if (!ValidStageDirectoryLeaf(leaf_name) || identity == nullptr || created == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stage directory preparation");
        return -EINVAL;
    }
    std::memset(identity, 0, sizeof(*identity));
    *created = 0;
    int root_fd = -1;
    std::string canonical_root;
    const int32_t root_status =
            OpenCanonicalStageRoot(stage_root, &root_fd, &canonical_root, error, error_size);
    if (root_status != 0) return root_status;
    if (TEMP_FAILURE_RETRY(mkdirat(root_fd, leaf_name, kPackageInstallerStageDirectoryMode)) != 0) {
        const int saved_errno = errno;
        close(root_fd);
        errno = saved_errno;
        return ErrnoStatus("mkdir PackageInstaller stage directory", error, error_size);
    }

    int directory_fd = -1;
    const int32_t verify_status =
            OpenVerifiedStageDirectoryAtRoot(root_fd, canonical_root, leaf_name, 0, 0, identity,
                                             &directory_fd, error, error_size);
    if (verify_status != 0) {
        close(root_fd);
        return verify_status;
    }
    if (TEMP_FAILURE_RETRY(fchmod(directory_fd, kPackageInstallerStageDirectoryMode)) != 0) {
        const int saved_errno = errno;
        close(directory_fd);
        const int rollback_fd = TEMP_FAILURE_RETRY(
                openat(root_fd, leaf_name, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
        if (rollback_fd >= 0) {
            struct stat rollback_metadata {};
            if (TEMP_FAILURE_RETRY(fstat(rollback_fd, &rollback_metadata)) == 0 &&
                static_cast<uint64_t>(rollback_metadata.st_dev) == identity->device &&
                static_cast<uint64_t>(rollback_metadata.st_ino) == identity->inode) {
                (void)unlinkat(root_fd, leaf_name, AT_REMOVEDIR);
            }
            close(rollback_fd);
        }
        close(root_fd);
        errno = saved_errno;
        return ErrnoStatus("chmod PackageInstaller stage directory", error, error_size);
    }
    close(directory_fd);
    close(root_fd);
    *created = 1;
    return 0;
}

extern "C" int32_t native_storage_verify_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name,
        NativeStorageStageDirectoryIdentity* identity, char* error, size_t error_size) {
    if (identity == nullptr) {
        SetError(error, error_size, "missing PackageInstaller stage directory identity output");
        return -EINVAL;
    }
    std::memset(identity, 0, sizeof(*identity));
    int directory_fd = -1;
    const int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, 0, 0, identity,
                                                      &directory_fd, error, error_size);
    if (directory_fd >= 0) close(directory_fd);
    return status;
}

extern "C" int32_t native_storage_open_verified_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, NativeStorageStageDirectoryIdentity* identity,
        int32_t* directory_fd, char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0 || identity == nullptr ||
        directory_fd == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stable stage directory request");
        return -EINVAL;
    }
    std::memset(identity, 0, sizeof(*identity));
    *directory_fd = -1;
    const int32_t status =
            OpenVerifiedStageDirectory(stage_root, leaf_name, expected_device, expected_inode,
                                       identity, directory_fd, error, error_size);
    if (status != 0 && *directory_fd >= 0) {
        close(*directory_fd);
        *directory_fd = -1;
    }
    return status;
}

extern "C" int32_t native_storage_rollback_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0) {
        SetError(error, error_size, "invalid PackageInstaller stage rollback identity");
        return -EINVAL;
    }
    int root_fd = -1;
    std::string canonical_root;
    const int32_t root_status =
            OpenCanonicalStageRoot(stage_root, &root_fd, &canonical_root, error, error_size);
    if (root_status != 0) return root_status;
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    const int32_t verify_status =
            OpenVerifiedStageDirectoryAtRoot(root_fd, canonical_root, leaf_name, expected_device,
                                             expected_inode, &identity, &directory_fd, error,
                                             error_size);
    if (verify_status != 0) {
        close(root_fd);
        return verify_status;
    }
    close(directory_fd);
    if (TEMP_FAILURE_RETRY(unlinkat(root_fd, leaf_name, AT_REMOVEDIR)) != 0) {
        const int saved_errno = errno;
        close(root_fd);
        errno = saved_errno;
        return ErrnoStatus("rollback PackageInstaller stage directory", error, error_size);
    }
    close(root_fd);
    return 0;
}

extern "C" int32_t native_storage_remove_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0) {
        SetError(error, error_size, "invalid PackageInstaller stage removal identity");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    const int32_t verify_status =
            OpenVerifiedStageDirectory(stage_root, leaf_name, expected_device, expected_inode,
                                       &identity, &directory_fd, error, error_size);
    if (verify_status != 0) return verify_status;
    close(directory_fd);
    return TranslateStatus(installd->rmPackageDir(leaf_name, identity.canonical_path), error,
                           error_size);
}

extern "C" int32_t native_storage_list_package_installer_stage(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, NativeStorageStageNameCallback callback,
        void* callback_context, char* error, size_t error_size) {
    if (callback == nullptr) {
        SetError(error, error_size, "missing PackageInstaller stage-name callback");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(
            stage_root, leaf_name, expected_stage_device, expected_stage_inode, &identity,
            &directory_fd, error, error_size);
    if (status != 0) return status;
    const int scan_fd = TEMP_FAILURE_RETRY(dup(directory_fd));
    if (scan_fd < 0) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("duplicate PackageInstaller stage directory", error, error_size);
    }
    DIR* directory = fdopendir(scan_fd);
    if (directory == nullptr) {
        const int saved_errno = errno;
        close(scan_fd);
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("open PackageInstaller stage directory stream", error, error_size);
    }
    errno = 0;
    while (status == 0) {
        dirent* entry = readdir(directory);
        if (entry == nullptr) break;
        if (std::strcmp(entry->d_name, ".") == 0 || std::strcmp(entry->d_name, "..") == 0) {
            continue;
        }
        if (!ValidExtFilename(entry->d_name) || std::strchr(entry->d_name, '\\') != nullptr) {
            SetError(error, error_size, "PackageInstaller stage contains an invalid file name");
            status = -EINVAL;
            break;
        }
        struct stat metadata {};
        if (TEMP_FAILURE_RETRY(fstatat(directory_fd, entry->d_name, &metadata,
                                      AT_SYMLINK_NOFOLLOW)) != 0) {
            status = ErrnoStatus("stat PackageInstaller stage entry", error, error_size);
            break;
        }
        if (!S_ISREG(metadata.st_mode)) {
            SetError(error, error_size,
                     "PackageInstaller stage contains a non-regular file entry");
            status = -EINVAL;
            break;
        }
        status = callback(callback_context, entry->d_name, error, error_size);
        errno = 0;
    }
    if (status == 0 && errno != 0) {
        status = ErrnoStatus("enumerate PackageInstaller stage directory", error, error_size);
    }
    const int saved_errno = errno;
    closedir(directory);
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_open_package_installer_stage_read(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, int32_t* fd, uint64_t* device,
        uint64_t* inode, char* error, size_t error_size) {
    if (!ValidExtFilename(name) || std::strchr(name, '\\') != nullptr || fd == nullptr ||
        device == nullptr || inode == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stage read request");
        return -EINVAL;
    }
    *fd = -1;
    *device = 0;
    *inode = 0;
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(
            stage_root, leaf_name, expected_stage_device, expected_stage_inode, &identity,
            &directory_fd, error, error_size);
    if (status != 0) return status;
    const int opened = TEMP_FAILURE_RETRY(
            openat(directory_fd, name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (opened < 0) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("open PackageInstaller stage file", error, error_size);
    }
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(opened, &metadata)) != 0) {
        const int saved_errno = errno;
        close(opened);
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("stat PackageInstaller stage file", error, error_size);
    }
    if (!S_ISREG(metadata.st_mode) || metadata.st_dev == 0 || metadata.st_ino == 0) {
        close(opened);
        close(directory_fd);
        SetError(error, error_size, "PackageInstaller stage entry is not a regular file");
        return -EINVAL;
    }
    close(directory_fd);
    *fd = opened;
    *device = static_cast<uint64_t>(metadata.st_dev);
    *inode = static_cast<uint64_t>(metadata.st_ino);
    return 0;
}

extern "C" int32_t native_storage_create_package_installer_remove_marker(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* marker_name, char* error, size_t error_size) {
    if (!ValidExtFilename(marker_name) || std::strchr(marker_name, '\\') != nullptr) {
        SetError(error, error_size, "invalid PackageInstaller remove marker");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(
            stage_root, leaf_name, expected_stage_device, expected_stage_inode, &identity,
            &directory_fd, error, error_size);
    if (status != 0) return status;
    const int marker_fd = TEMP_FAILURE_RETRY(openat(
            directory_fd, marker_name, O_CREAT | O_WRONLY | O_CLOEXEC | O_NOFOLLOW, 0));
    if (marker_fd < 0) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("create PackageInstaller remove marker", error, error_size);
    }
    if (TEMP_FAILURE_RETRY(fchmod(marker_fd, 0)) != 0) {
        status = ErrnoStatus("chmod PackageInstaller remove marker", error, error_size);
    }
    const int saved_errno = errno;
    close(marker_fd);
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_remove_package_installer_stage_path(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, char* error, size_t error_size) {
    if (!ValidExtFilename(name) || std::strchr(name, '\\') != nullptr) {
        SetError(error, error_size, "invalid PackageInstaller stage removal name");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(
            stage_root, leaf_name, expected_stage_device, expected_stage_inode, &identity,
            &directory_fd, error, error_size);
    if (status != 0) return status;
    if (TEMP_FAILURE_RETRY(unlinkat(directory_fd, name, 0)) != 0 && errno != ENOENT) {
        status = ErrnoStatus("remove PackageInstaller stage path", error, error_size);
    }
    const int saved_errno = errno;
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_link_package_installer_stage_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* source_path, char* destination_path,
        size_t destination_path_size, int32_t* destination_fd, uint64_t* device, uint64_t* inode,
        char* error, size_t error_size) {
    if (source_path == nullptr || source_path[0] != '/' || destination_path == nullptr ||
        destination_path_size == 0 || destination_fd == nullptr || device == nullptr ||
        inode == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller hard-link request");
        return -EINVAL;
    }
    const char* separator = std::strrchr(source_path, '/');
    const char* name = separator == nullptr ? source_path : separator + 1;
    if (!ValidExtFilename(name) || std::strchr(name, '\\') != nullptr) {
        SetError(error, error_size, "invalid PackageInstaller hard-link source name");
        return -EINVAL;
    }
    *destination_fd = -1;
    *device = 0;
    *inode = 0;
    destination_path[0] = '\0';
    const int source_fd = TEMP_FAILURE_RETRY(open(source_path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (source_fd < 0) {
        return ErrnoStatus("open PackageInstaller hard-link source", error, error_size);
    }
    struct stat source_metadata {};
    if (TEMP_FAILURE_RETRY(fstat(source_fd, &source_metadata)) != 0) {
        const int saved_errno = errno;
        close(source_fd);
        errno = saved_errno;
        return ErrnoStatus("stat PackageInstaller hard-link source", error, error_size);
    }
    if (!S_ISREG(source_metadata.st_mode)) {
        close(source_fd);
        SetError(error, error_size, "PackageInstaller hard-link source is not regular");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(
            stage_root, leaf_name, expected_stage_device, expected_stage_inode, &stage_identity,
            &directory_fd, error, error_size);
    if (status == 0 &&
        TEMP_FAILURE_RETRY(linkat(AT_FDCWD, source_path, directory_fd, name, 0)) != 0) {
        status = ErrnoStatus("link PackageInstaller stage file", error, error_size);
    }
    int linked_fd = -1;
    if (status == 0) {
        linked_fd = TEMP_FAILURE_RETRY(
                openat(directory_fd, name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
        if (linked_fd < 0) {
            status = ErrnoStatus("open linked PackageInstaller stage file", error, error_size);
        }
    }
    struct stat linked_metadata {};
    if (status == 0 && TEMP_FAILURE_RETRY(fstat(linked_fd, &linked_metadata)) != 0) {
        status = ErrnoStatus("stat linked PackageInstaller stage file", error, error_size);
    }
    if (status == 0 && !S_ISREG(linked_metadata.st_mode)) {
        SetError(error, error_size, "linked PackageInstaller stage entry is not regular");
        status = -EINVAL;
    }
    if (status == 0 &&
        (source_metadata.st_dev != linked_metadata.st_dev ||
         source_metadata.st_ino != linked_metadata.st_ino)) {
        SetError(error, error_size, "PackageInstaller hard-link source changed during link");
        status = -ESTALE;
    }
    if (status == 0 && TEMP_FAILURE_RETRY(fchmod(linked_fd, 0644)) != 0) {
        status = ErrnoStatus("chmod linked PackageInstaller stage file", error, error_size);
    }
    const int path_length = status == 0
            ? std::snprintf(destination_path, destination_path_size, "%s/%s",
                            stage_identity.canonical_path, name)
            : -1;
    if (status == 0 &&
        (path_length < 0 || static_cast<size_t>(path_length) >= destination_path_size)) {
        SetError(error, error_size, "PackageInstaller hard-link destination path is too long");
        status = -ENAMETOOLONG;
    }
    if (status != 0 && directory_fd >= 0) unlinkat(directory_fd, name, 0);
    const int saved_errno = errno;
    close(source_fd);
    if (status != 0 && linked_fd >= 0) close(linked_fd);
    if (directory_fd >= 0) close(directory_fd);
    errno = saved_errno;
    if (status != 0) return status;
    *destination_fd = linked_fd;
    *device = static_cast<uint64_t>(linked_metadata.st_dev);
    *inode = static_cast<uint64_t>(linked_metadata.st_ino);
    return 0;
}

extern "C" int32_t native_storage_probe_package_installer_checksum_target(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* apk_name,
        NativeStorageChecksumFileIdentity* apk_identity, char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 ||
        !ValidChecksumApkName(apk_name) || apk_identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum target request");
        return -EINVAL;
    }
    *apk_identity = {};
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    const int32_t stage_status =
            OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                       expected_stage_inode, &stage_identity, &directory_fd, error,
                                       error_size);
    if (stage_status != 0) return stage_status;
    int apk_fd = -1;
    const int32_t target_status = OpenChecksumFileAt(directory_fd, apk_name, 0, 0, &apk_fd,
                                                     apk_identity, error, error_size);
    const int saved_errno = errno;
    if (apk_fd >= 0) close(apk_fd);
    close(directory_fd);
    errno = saved_errno;
    return target_status;
}

extern "C" int32_t native_storage_open_package_installer_checksum_bundle(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* apk_name, uint64_t expected_apk_device,
        uint64_t expected_apk_inode, NativeStorageChecksumFileBundle* bundle, char* error,
        size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || expected_apk_device == 0 ||
        expected_apk_inode == 0 || !ValidChecksumApkName(apk_name) || bundle == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum bundle request");
        return -EINVAL;
    }
    *bundle = {};
    bundle->apk_fd = -1;
    bundle->digests_fd = -1;
    bundle->signature_fd = -1;
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                                expected_stage_inode, &stage_identity,
                                                &directory_fd, error, error_size);
    if (status != 0) return status;
    status = OpenChecksumFileAt(directory_fd, apk_name, expected_apk_device, expected_apk_inode,
                                &bundle->apk_fd, &bundle->apk_identity, error, error_size);
    if (status != 0) {
        close(directory_fd);
        return status;
    }

    std::string digests_name(apk_name);
    digests_name.replace(digests_name.size() - 4, 4, ".digests");
    if (digests_name.size() <= 255) {
        status = OpenChecksumFileAt(directory_fd, digests_name.c_str(), 0, 0,
                                    &bundle->digests_fd, &bundle->digests_identity, error,
                                    error_size);
        if (status == -ENOENT) {
            status = 0;
            if (error != nullptr && error_size != 0) error[0] = '\0';
        }
    }
    if (status == 0 && bundle->digests_fd >= 0) {
        const std::string signature_name = digests_name + ".signature";
        if (signature_name.size() <= 255) {
            status = OpenChecksumFileAt(directory_fd, signature_name.c_str(), 0, 0,
                                        &bundle->signature_fd, &bundle->signature_identity, error,
                                        error_size);
            if (status == -ENOENT) {
                status = 0;
                if (error != nullptr && error_size != 0) error[0] = '\0';
            }
        }
    }
    const int saved_errno = errno;
    close(directory_fd);
    errno = saved_errno;
    if (status != 0) CloseChecksumBundle(bundle);
    return status;
}

extern "C" int32_t native_storage_recheck_package_installer_checksum_fully_loaded(
        int32_t apk_fd, uint64_t expected_device, uint64_t expected_inode, int32_t* load_state,
        char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0 || load_state == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum load-state request");
        return -EINVAL;
    }
    NativeStorageChecksumFileIdentity identity{};
    const int32_t identity_status = ChecksumFileIdentityFromFd(
            apk_fd, expected_device, expected_inode, &identity, error, error_size);
    if (identity_status != 0) return identity_status;
    if (!IncFs_IsIncFsFd(apk_fd)) {
        *load_state = NATIVE_STORAGE_CHECKSUM_NOT_INCREMENTAL;
        return 0;
    }
    const int32_t loaded = IncFs_IsFullyLoaded(apk_fd);
    if (loaded == 0) {
        *load_state = NATIVE_STORAGE_CHECKSUM_INCREMENTAL_FULL;
        return 0;
    }
    if (loaded == -ENODATA) {
        *load_state = NATIVE_STORAGE_CHECKSUM_INCREMENTAL_MISSING_BLOCKS;
        return 0;
    }
    errno = -loaded;
    return ErrnoStatus("query IncFS checksum target loading state", error, error_size);
}

extern "C" int32_t native_storage_get_package_installer_checksum_merkle_fact(
        int32_t apk_fd, uint64_t expected_device, uint64_t expected_inode,
        NativeStorageChecksumMerkleFact* fact, char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0 || fact == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum Merkle request");
        return -EINVAL;
    }
    *fact = {};
    NativeStorageChecksumFileIdentity identity{};
    const int32_t identity_status = ChecksumFileIdentityFromFd(
            apk_fd, expected_device, expected_inode, &identity, error, error_size);
    if (identity_status != 0) return identity_status;

    alignas(fsverity_digest)
            std::array<uint8_t, sizeof(fsverity_digest) + NATIVE_STORAGE_CHECKSUM_SHA256_SIZE>
                    verity_bytes{};
    auto* verity_digest = reinterpret_cast<fsverity_digest*>(verity_bytes.data());
    verity_digest->digest_size = NATIVE_STORAGE_CHECKSUM_SHA256_SIZE;
    if (TEMP_FAILURE_RETRY(ioctl(apk_fd, FS_IOC_MEASURE_VERITY, verity_digest)) == 0) {
        if (verity_digest->digest_algorithm != FS_VERITY_HASH_ALG_SHA256 ||
            verity_digest->digest_size != NATIVE_STORAGE_CHECKSUM_SHA256_SIZE) {
            SetError(error, error_size, "fs-verity returned a non-SHA256 checksum fact");
            return -EINVAL;
        }
        fact->kind = NATIVE_STORAGE_CHECKSUM_MERKLE_FSVERITY_SHA256;
        fact->file_size = identity.size;
        std::memcpy(fact->digest, verity_digest->digest, sizeof(fact->digest));
        return 0;
    }

    if (!IncFs_IsIncFsFd(apk_fd)) return 0;
    std::array<uint8_t, NATIVE_STORAGE_CHECKSUM_INCFS_SIGNATURE_CAPACITY> signature{};
    incfs_get_file_sig_args signature_args{};
    signature_args.file_signature = reinterpret_cast<uint64_t>(signature.data());
    signature_args.file_signature_buf_size = signature.size();
    if (TEMP_FAILURE_RETRY(ioctl(apk_fd, INCFS_IOC_READ_FILE_SIGNATURE, &signature_args)) != 0) {
        if (errno == ENODATA || errno == ENOTTY || errno == EOPNOTSUPP) return 0;
        return ErrnoStatus("read IncFS v4 checksum signature", error, error_size);
    }
    if (signature_args.file_signature_len_out == 0 ||
        signature_args.file_signature_len_out > signature.size()) {
        SetError(error, error_size, "IncFS returned an invalid v4 signature length");
        return -EINVAL;
    }
    return ParseIncFsV4MerkleFact(signature.data(), signature_args.file_signature_len_out,
                                  identity.size, fact, error, error_size);
}

extern "C" int32_t native_storage_remove_exact_package_installer_checksum_companion(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* companion_name, uint64_t expected_device,
        uint64_t expected_inode, char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || expected_device == 0 ||
        expected_inode == 0 || !ValidExtFilename(companion_name) ||
        std::strchr(companion_name, '\\') != nullptr) {
        SetError(error, error_size, "invalid PackageInstaller checksum companion removal");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    const int32_t stage_status =
            OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                       expected_stage_inode, &stage_identity, &directory_fd, error,
                                       error_size);
    if (stage_status != 0) return stage_status;

    NativeStorageChecksumFileIdentity identity{};
    int companion_fd = -1;
    int32_t status = OpenChecksumFileAt(directory_fd, companion_name, expected_device,
                                        expected_inode, &companion_fd, &identity, error, error_size);
    if (status == -ENOENT) {
        close(directory_fd);
        if (error != nullptr && error_size != 0) error[0] = '\0';
        return 1;
    }
    if (status == -ESTALE || status == -ELOOP) {
        if (companion_fd >= 0) close(companion_fd);
        close(directory_fd);
        if (error != nullptr && error_size != 0) error[0] = '\0';
        return 2;
    }
    if (status != 0) {
        close(directory_fd);
        return status;
    }
    close(companion_fd);

    struct stat current {};
    if (TEMP_FAILURE_RETRY(fstatat(directory_fd, companion_name, &current,
                                  AT_SYMLINK_NOFOLLOW)) != 0) {
        const int saved_errno = errno;
        close(directory_fd);
        if (saved_errno == ENOENT) return 1;
        errno = saved_errno;
        return ErrnoStatus("recheck PackageInstaller checksum companion", error, error_size);
    }
    if (!S_ISREG(current.st_mode) || static_cast<uint64_t>(current.st_dev) != expected_device ||
        static_cast<uint64_t>(current.st_ino) != expected_inode) {
        close(directory_fd);
        return 2;
    }
    if (TEMP_FAILURE_RETRY(unlinkat(directory_fd, companion_name, 0)) != 0) {
        const int saved_errno = errno;
        close(directory_fd);
        if (saved_errno == ENOENT) return 1;
        errno = saved_errno;
        return ErrnoStatus("remove PackageInstaller checksum companion", error, error_size);
    }
    close(directory_fd);
    return 0;
}

extern "C" int32_t native_storage_enumerate_package_installer_validation_files(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, NativeStorageValidationFileCallback callback,
        void* callback_context, char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || callback == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation enumeration request");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                                expected_stage_inode, &stage_identity,
                                                &directory_fd, error, error_size);
    if (status != 0) return status;

    std::vector<std::string> names;
    status = ListValidationFileNames(directory_fd, &names, error, error_size);
    struct OpenedFile {
        std::string name;
        int fd;
        NativeStorageValidationFileIdentity identity;
    };
    std::vector<OpenedFile> opened;
    if (status == 0) {
        opened.reserve(names.size());
        for (const std::string& name : names) {
            OpenedFile file{name, -1, {}};
            status = OpenValidationFileAt(directory_fd, name.c_str(), 0, 0, UINT64_MAX, &file.fd,
                                          &file.identity, error, error_size);
            if (status != 0) break;
            opened.push_back(std::move(file));
        }
    }
    std::vector<std::string> rechecked_names;
    if (status == 0) {
        status = ListValidationFileNames(directory_fd, &rechecked_names, error, error_size);
        if (status == 0 && rechecked_names != names) {
            SetError(error, error_size,
                     "PackageInstaller validation directory changed during enumeration");
            status = -ESTALE;
        }
    }
    if (status == 0) {
        for (OpenedFile& file : opened) {
            NativeStorageValidationFileIdentity current{};
            status = ValidationFileIdentityFromFd(file.fd, file.identity.device,
                                                  file.identity.inode, file.identity.size,
                                                  &current, error, error_size);
            if (status != 0) break;
            status = callback(callback_context, file.name.c_str(), file.fd, &file.identity, error,
                              error_size);
            if (status != 0) break;
            file.fd = -1;
        }
    }
    const int saved_errno = errno;
    for (const OpenedFile& file : opened) {
        if (file.fd >= 0) close(file.fd);
    }
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_revalidate_package_installer_validation_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, uint64_t expected_device,
        uint64_t expected_inode, uint64_t expected_size,
        NativeStorageValidationFileIdentity* identity, int32_t* fd, char* error,
        size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || expected_device == 0 ||
        expected_inode == 0 || identity == nullptr || fd == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation recheck request");
        return -EINVAL;
    }
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                                expected_stage_inode, &stage_identity,
                                                &directory_fd, error, error_size);
    if (status != 0) return status;
    *fd = -1;
    status = OpenValidationFileAt(directory_fd, name, expected_device, expected_inode,
                                  expected_size, fd, identity, error, error_size);
    const int saved_errno = errno;
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_write_package_installer_validation_sidecar(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, const uint8_t* bytes, size_t byte_count,
        NativeStorageValidationFileIdentity* identity, char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || !ValidExtFilename(name) ||
        std::strchr(name, '\\') != nullptr || (byte_count != 0 && bytes == nullptr) ||
        identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation sidecar request");
        return -EINVAL;
    }
    *identity = {};
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                                expected_stage_inode, &stage_identity,
                                                &directory_fd, error, error_size);
    if (status != 0) return status;
    if (IncFs_IsIncFsFd(directory_fd)) {
        close(directory_fd);
        return 1;
    }
    struct stat destination {};
    if (TEMP_FAILURE_RETRY(fstatat(directory_fd, name, &destination, AT_SYMLINK_NOFOLLOW)) == 0) {
        close(directory_fd);
        SetError(error, error_size, "PackageInstaller validation sidecar already exists");
        return -EEXIST;
    }
    if (errno != ENOENT) {
        const int saved_errno = errno;
        close(directory_fd);
        errno = saved_errno;
        return ErrnoStatus("check PackageInstaller validation sidecar destination", error,
                           error_size);
    }

    std::string temporary_name;
    int temporary_fd = -1;
    status = CreateValidationTempFile(directory_fd, &temporary_name, &temporary_fd, error,
                                      error_size);
    if (status == 0) status = WriteAll(temporary_fd, bytes, byte_count, error, error_size);
    if (status == 0 && TEMP_FAILURE_RETRY(fchmod(temporary_fd, 0644)) != 0) {
        status = ErrnoStatus("chmod PackageInstaller validation sidecar", error, error_size);
    }
    if (status == 0 && TEMP_FAILURE_RETRY(fsync(temporary_fd)) != 0) {
        status = ErrnoStatus("fsync PackageInstaller validation sidecar", error, error_size);
    }
    if (temporary_fd >= 0) close(temporary_fd);
    if (status == 0) {
        status = RenameNoReplaceAt(directory_fd, temporary_name.c_str(), directory_fd, name, error,
                                   error_size);
    }
    if (status != 0) {
        unlinkat(directory_fd, temporary_name.c_str(), 0);
    } else {
        int published_fd = -1;
        status = OpenValidationFileAt(directory_fd, name, 0, 0, UINT64_MAX, &published_fd,
                                      identity, error, error_size);
        if (published_fd >= 0) close(published_fd);
    }
    const int saved_errno = errno;
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_rename_package_installer_validation_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* source_name, uint64_t expected_device,
        uint64_t expected_inode, uint64_t expected_size, const char* target_name,
        NativeStorageValidationFileIdentity* identity, char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || expected_device == 0 ||
        expected_inode == 0 || !ValidExtFilename(source_name) || !ValidExtFilename(target_name) ||
        std::strchr(source_name, '\\') != nullptr || std::strchr(target_name, '\\') != nullptr ||
        identity == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller validation rename request");
        return -EINVAL;
    }
    *identity = {};
    NativeStorageStageDirectoryIdentity stage_identity{};
    int directory_fd = -1;
    int32_t status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                                expected_stage_inode, &stage_identity,
                                                &directory_fd, error, error_size);
    if (status != 0) return status;
    int source_fd = -1;
    NativeStorageValidationFileIdentity source_identity{};
    status = OpenValidationFileAt(directory_fd, source_name, expected_device, expected_inode,
                                  expected_size, &source_fd, &source_identity, error, error_size);
    if (status == 0 && std::strcmp(source_name, target_name) != 0) {
        status = RenameNoReplaceAt(directory_fd, source_name, directory_fd, target_name, error,
                                   error_size);
    }
    if (status == 0) {
        int target_fd = -1;
        status = OpenValidationFileAt(directory_fd, target_name, expected_device, expected_inode,
                                      expected_size, &target_fd, identity, error, error_size);
        if (target_fd >= 0) close(target_fd);
    }
    const int saved_errno = errno;
    if (source_fd >= 0) close(source_fd);
    close(directory_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_open_package_installer_inherited_source(
        const char* canonical_path, NativeStorageValidationFileIdentity* identity, int32_t* fd,
        char* error, size_t error_size) {
    if (canonical_path == nullptr || canonical_path[0] != '/' || identity == nullptr ||
        fd == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller inherited-file source");
        return -EINVAL;
    }
    *identity = {};
    *fd = -1;
    char resolved[PATH_MAX] = {};
    if (realpath(canonical_path, resolved) == nullptr) {
        return ErrnoStatus("resolve PackageInstaller inherited-file source", error, error_size);
    }
    if (std::strcmp(canonical_path, resolved) != 0) {
        SetError(error, error_size, "PackageInstaller inherited-file source is not canonical");
        return -EINVAL;
    }
    const int source_fd = TEMP_FAILURE_RETRY(open(canonical_path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (source_fd < 0) {
        return ErrnoStatus("open PackageInstaller inherited-file source", error, error_size);
    }
    const int32_t status = ValidationFileIdentityFromFd(source_fd, 0, 0, UINT64_MAX, identity,
                                                        error, error_size);
    if (status != 0) {
        close(source_fd);
        return status;
    }
    *fd = source_fd;
    return 0;
}

extern "C" int32_t native_storage_materialize_package_installer_inherited_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, int32_t source_fd, uint64_t expected_source_device,
        uint64_t expected_source_inode, uint64_t expected_source_size, const char* target_relative,
        int32_t materialization, NativeStorageValidationFileIdentity* identity, int32_t* target_fd,
        char* error, size_t error_size) {
    if (expected_stage_device == 0 || expected_stage_inode == 0 || expected_source_device == 0 ||
        expected_source_inode == 0 || (materialization != 1 && materialization != 2) ||
        identity == nullptr || target_fd == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller inherited-file materialization");
        return -EINVAL;
    }
    *identity = {};
    *target_fd = -1;
    NativeStorageValidationFileIdentity source_identity{};
    int32_t status = ValidationFileIdentityFromFd(source_fd, expected_source_device,
                                                  expected_source_inode, expected_source_size,
                                                  &source_identity, error, error_size);
    if (status != 0) return status;
    NativeStorageStageDirectoryIdentity stage_identity{};
    int stage_fd = -1;
    status = OpenVerifiedStageDirectory(stage_root, leaf_name, expected_stage_device,
                                        expected_stage_inode, &stage_identity, &stage_fd, error,
                                        error_size);
    if (status != 0) return status;
    if (IncFs_IsIncFsFd(stage_fd)) {
        close(stage_fd);
        return 1;
    }
    int parent_fd = -1;
    std::string target_leaf;
    status = OpenValidationTargetParent(stage_fd, target_relative, &parent_fd, &target_leaf, error,
                                        error_size);
    close(stage_fd);
    if (status != 0) return status;
    struct stat existing {};
    if (TEMP_FAILURE_RETRY(
                fstatat(parent_fd, target_leaf.c_str(), &existing, AT_SYMLINK_NOFOLLOW)) == 0) {
        close(parent_fd);
        SetError(error, error_size, "PackageInstaller inherited-file destination already exists");
        return -EEXIST;
    }
    if (errno != ENOENT) {
        const int saved_errno = errno;
        close(parent_fd);
        errno = saved_errno;
        return ErrnoStatus("check PackageInstaller inherited-file destination", error, error_size);
    }
    if (materialization == 1) {
        if (TEMP_FAILURE_RETRY(linkat(source_fd, "", parent_fd, target_leaf.c_str(),
                                      AT_EMPTY_PATH)) != 0) {
            status = ErrnoStatus("link exact PackageInstaller inherited file", error, error_size);
        } else {
            status = OpenValidationFileAt(parent_fd, target_leaf.c_str(), expected_source_device,
                                          expected_source_inode, expected_source_size, target_fd,
                                          identity, error, error_size);
        }
    } else {
        status = CopyExactInheritedFile(source_fd, expected_source_size, parent_fd,
                                        target_leaf.c_str(), identity, target_fd, error,
                                        error_size);
    }
    const int saved_errno = errno;
    close(parent_fd);
    errno = saved_errno;
    return status;
}

extern "C" int32_t native_storage_open_package_installer_file_bridge(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, const char* name, uint32_t mode, int64_t offset_bytes,
        int64_t length_bytes, NativeStorageStageWriterAuthorizeCallback authorize,
        NativeStorageStageWriterAllocateCallback allocate,
        NativeStorageStageWriterClosedCallback closed, void* callback_context,
        NativeStorageStageFileBridge** bridge, int32_t* client_fd, void** original_failure,
        char* error, size_t error_size) {
    if (expected_device == 0 || expected_inode == 0 || offset_bytes < 0 || length_bytes < -1 ||
        authorize == nullptr || allocate == nullptr || closed == nullptr ||
        callback_context == nullptr || bridge == nullptr || client_fd == nullptr ||
        original_failure == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller FileBridge request");
        return -EINVAL;
    }
    *bridge = nullptr;
    *client_fd = -1;
    // The synchronous allocation call returns the opaque failure to Rust.
    // No bridge or worker owns it; C++ never reads its layout or releases it.
    *original_failure = nullptr;
    char callback_error[NATIVE_STORAGE_APP_DATA_ERROR_CAPACITY] = {};
    int32_t status = authorize(callback_context, callback_error, sizeof(callback_error));
    if (status != 0) {
        SetError(error, error_size,
                 callback_error[0] == '\0' ? "PackageInstaller stage lease is stale"
                                           : callback_error);
        return status;
    }

    int target_fd = -1;
    status = OpenLeaseStageFile(stage_root, leaf_name, expected_device, expected_inode, name, mode,
                                &target_fd, error, error_size);
    if (status != 0) return status;
    if (length_bytes > 0) {
        std::memset(callback_error, 0, sizeof(callback_error));
        status = allocate(callback_context, target_fd, length_bytes, callback_error,
                          sizeof(callback_error), original_failure);
        if (status != 0) {
            close(target_fd);
            SetError(error, error_size,
                     callback_error[0] == '\0' ? "PackageInstaller stage allocation failed"
                                               : callback_error);
            return status;
        }
    }
    if (TEMP_FAILURE_RETRY(lseek(target_fd, offset_bytes, SEEK_SET)) < 0) {
        const int saved_errno = errno;
        close(target_fd);
        errno = saved_errno;
        return ErrnoStatus("seek PackageInstaller FileBridge target", error, error_size);
    }
    std::memset(callback_error, 0, sizeof(callback_error));
    status = authorize(callback_context, callback_error, sizeof(callback_error));
    if (status != 0) {
        close(target_fd);
        SetError(error, error_size,
                 callback_error[0] == '\0' ? "PackageInstaller stage lease is stale"
                                           : callback_error);
        return status;
    }

    int socket_fds[2] = {-1, -1};
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, socket_fds) != 0) {
        const int saved_errno = errno;
        close(target_fd);
        errno = saved_errno;
        return ErrnoStatus("create PackageInstaller FileBridge socket pair", error, error_size);
    }
    int control_fd = fcntl(socket_fds[0], F_DUPFD_CLOEXEC, 0);
    if (control_fd < 0) {
        const int saved_errno = errno;
        close(target_fd);
        close(socket_fds[0]);
        close(socket_fds[1]);
        errno = saved_errno;
        return ErrnoStatus("duplicate PackageInstaller FileBridge control socket", error,
                           error_size);
    }

    sp<PackageInstallerFileBridgeState> state = new (std::nothrow)
            PackageInstallerFileBridgeState(stage_root, leaf_name, expected_device, expected_inode,
                                            target_fd, socket_fds[0], control_fd, authorize, closed,
                                            callback_context);
    if (state == nullptr) {
        if (target_fd >= 0) close(target_fd);
        if (socket_fds[0] >= 0) close(socket_fds[0]);
        close(socket_fds[1]);
        if (control_fd >= 0) close(control_fd);
        SetError(error, error_size, "allocate PackageInstaller FileBridge state");
        return -ENOMEM;
    }
    target_fd = -1;
    socket_fds[0] = -1;
    control_fd = -1;
    auto* result = new (std::nothrow) NativeStorageStageFileBridge{state};
    if (result == nullptr) {
        close(socket_fds[1]);
        SetError(error, error_size, "allocate PackageInstaller FileBridge handle");
        return -ENOMEM;
    }
    std::string start_error;
    status = state->Start(&start_error);
    if (status != 0) {
        delete result;
        close(socket_fds[1]);
        SetError(error, error_size, start_error.c_str());
        return status;
    }
    *bridge = result;
    *client_fd = socket_fds[1];
    return 0;
}

extern "C" int32_t native_storage_activate_package_installer_file_bridge(
        NativeStorageStageFileBridge* bridge, char* error, size_t error_size) {
    if (bridge == nullptr || bridge->state == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller FileBridge activation");
        return -EINVAL;
    }
    std::string message;
    const int32_t status = bridge->state->Activate(&message);
    if (status != 0) SetError(error, error_size, message.c_str());
    return status;
}

extern "C" int32_t native_storage_fsync_package_installer_file_bridge(
        NativeStorageStageFileBridge* bridge, char* error, size_t error_size) {
    if (bridge == nullptr || bridge->state == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller FileBridge fsync");
        return -EINVAL;
    }
    std::string message;
    const int32_t status = bridge->state->Fsync(&message);
    if (status != 0) SetError(error, error_size, message.c_str());
    return status;
}

extern "C" int32_t native_storage_close_package_installer_file_bridge(
        NativeStorageStageFileBridge* bridge, char* error, size_t error_size) {
    if (bridge == nullptr || bridge->state == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller FileBridge close");
        return -EINVAL;
    }
    std::string message;
    const int32_t status = bridge->state->Close(&message);
    if (status != 0) SetError(error, error_size, message.c_str());
    return status;
}

extern "C" int32_t native_storage_revoke_package_installer_file_bridge(
        NativeStorageStageFileBridge* bridge, char* error, size_t error_size) {
    if (bridge == nullptr || bridge->state == nullptr) {
        SetError(error, error_size, "invalid PackageInstaller FileBridge revoke");
        return -EINVAL;
    }
    std::string message;
    const int32_t status = bridge->state->Revoke(&message);
    if (status != 0) SetError(error, error_size, message.c_str());
    return status;
}

extern "C" void native_storage_destroy_package_installer_file_bridge(
        NativeStorageStageFileBridge* bridge) {
    delete bridge;
}

extern "C" int32_t native_storage_supports_checkpoint(int32_t* supported, char* error,
                                                      size_t error_size) {
    if (supported == nullptr) return -EINVAL;
    bool result = false;
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    const int32_t status = TranslateStatus(vold->supportsCheckpoint(&result), error, error_size);
    if (status == 0) *supported = result ? 1 : 0;
    return status;
}

extern "C" int32_t native_storage_vold_ping(char* error, size_t error_size) {
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    const android::status_t status = android::IInterface::asBinder(vold)->pingBinder();
    if (status == android::OK) return 0;
    SetError(error, error_size, StringPrintf("vold ping failed: %d", status));
    return status;
}

extern "C" int32_t native_storage_needs_checkpoint(int32_t* needed, char* error,
                                                   size_t error_size) {
    if (needed == nullptr) return -EINVAL;
    bool result = false;
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    const int32_t status = TranslateStatus(vold->needsCheckpoint(&result), error, error_size);
    if (status == 0) *needed = result ? 1 : 0;
    return status;
}

extern "C" int32_t native_storage_start_checkpoint(int32_t retries, char* error,
                                                   size_t error_size) {
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    return TranslateStatus(vold->startCheckpoint(retries), error, error_size);
}

extern "C" int32_t native_storage_commit_checkpoint(char* error, size_t error_size) {
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    return TranslateStatus(vold->commitChanges(), error, error_size);
}

extern "C" int32_t native_storage_abort_checkpoint(const char* message, int32_t retry, char* error,
                                                   size_t error_size) {
    if (message == nullptr || message[0] == '\0') {
        SetError(error, error_size, "invalid checkpoint abort message");
        return -EINVAL;
    }
    const auto vold = GetVold(error, error_size);
    if (vold == nullptr) return -ENODEV;
    return TranslateStatus(vold->abortChanges(message, retry != 0), error, error_size);
}

extern "C" int32_t native_storage_installd_ping(char* error, size_t error_size) {
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    const android::status_t status = android::IInterface::asBinder(installd)->pingBinder();
    if (status == android::OK) return 0;
    SetError(error, error_size, StringPrintf("installd ping failed: %d", status));
    return status;
}

extern "C" int32_t native_storage_create_app_data_batch(const NativeStorageCreateAppDataArgs* args,
                                                        size_t args_count,
                                                        NativeStorageCreateAppDataResult* results,
                                                        char* error, size_t error_size) {
    if (args == nullptr || results == nullptr || args_count == 0 || args_count > 256) {
        SetError(error, error_size, "invalid createAppDataBatched arguments");
        return -EINVAL;
    }
    std::vector<android::os::CreateAppDataArgs> native_args;
    native_args.reserve(args_count);
    for (size_t index = 0; index < args_count; ++index) {
        const auto& input = args[index];
        if (!ValidPackageName(input.package_name) || !ValidRequiredString(input.se_info) ||
            input.user_id < 0 || input.app_id < 0 || input.target_sdk_version < 0 ||
            (input.flags & ~(0x1 | 0x2 | 0x8)) != 0 || (input.flags & (0x1 | 0x2)) == 0) {
            SetError(error, error_size, "invalid createAppDataBatched entry");
            return -EINVAL;
        }
        android::os::CreateAppDataArgs output;
        output.uuid = OptionalString(input.volume_uuid);
        output.packageName = input.package_name;
        output.userId = input.user_id;
        output.flags = input.flags;
        output.appId = input.app_id;
        // Android 14 Installer disables appId migration (b/221088088).
        output.previousAppId = 0;
        output.seInfo = input.se_info;
        output.targetSdkVersion = input.target_sdk_version;
        native_args.push_back(std::move(output));
    }

    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    std::vector<android::os::CreateAppDataResult> native_results;
    const int32_t status =
            TranslateStatus(installd->createAppDataBatched(native_args, &native_results), error,
                            error_size);
    if (status != 0) return status;
    if (native_results.size() != args_count) {
        SetError(error, error_size,
                 "installd returned the wrong createAppDataBatched result count");
        return -EPROTO;
    }
    for (size_t index = 0; index < args_count; ++index) {
        results[index].ce_data_inode = native_results[index].ceDataInode;
        results[index].exception_code = native_results[index].exceptionCode;
        std::memset(results[index].exception_message, 0, sizeof(results[index].exception_message));
        if (native_results[index].exceptionCode != 0) {
            SetError(results[index].exception_message, sizeof(results[index].exception_message),
                     native_results[index].exceptionMessage);
        }
    }
    return 0;
}

extern "C" int32_t native_storage_destroy_app_data(const char* volume_uuid,
                                                   const char* package_name, int32_t user_id,
                                                   int32_t flags, int64_t ce_data_inode,
                                                   char* error, size_t error_size) {
    if (!ValidPackageName(package_name) || user_id < 0 || (flags & (0x1 | 0x2)) == 0 ||
        (flags & ~(0x1 | 0x2)) != 0) {
        SetError(error, error_size, "invalid destroyAppData arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->destroyAppData(OptionalString(volume_uuid), package_name,
                                                    user_id, flags, ce_data_inode),
                           error, error_size);
}

extern "C" int32_t native_storage_link_native_library_directory(const char* volume_uuid,
                                                                const char* package_name,
                                                                const char* path, int32_t user_id,
                                                                char* error, size_t error_size) {
    if (!ValidPackageName(package_name) || !ValidRequiredString(path) || path[0] != '/' ||
        user_id < 0) {
        SetError(error, error_size, "invalid linkNativeLibraryDirectory arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->linkNativeLibraryDirectory(OptionalString(volume_uuid),
                                                                package_name, path, user_id),
                           error, error_size);
}

extern "C" int32_t native_storage_restorecon_app_data(const char* volume_uuid,
                                                      const char* package_name, int32_t user_id,
                                                      int32_t flags, int32_t app_id,
                                                      const char* se_info, char* error,
                                                      size_t error_size) {
    if (!ValidPackageName(package_name) || !ValidRequiredString(se_info) || user_id < 0 ||
        app_id < 0 || (flags & (0x1 | 0x2)) == 0 || (flags & ~(0x1 | 0x2)) != 0) {
        SetError(error, error_size, "invalid restoreconAppData arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->restoreconAppData(OptionalString(volume_uuid), package_name,
                                                       user_id, flags, app_id, se_info),
                           error, error_size);
}

extern "C" int32_t native_storage_migrate_app_data(const char* volume_uuid,
                                                   const char* package_name, int32_t user_id,
                                                   int32_t target_storage_flag, char* error,
                                                   size_t error_size) {
    if (!ValidPackageName(package_name) || user_id < 0 ||
        (target_storage_flag != 0x1 && target_storage_flag != 0x2)) {
        SetError(error, error_size, "invalid migrateAppData arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->migrateAppData(OptionalString(volume_uuid), package_name,
                                                    user_id, target_storage_flag),
                           error, error_size);
}

extern "C" int32_t native_storage_clear_app_data(const char* volume_uuid, const char* package_name,
                                                 int32_t user_id, int32_t flags,
                                                 int64_t ce_data_inode, char* error,
                                                 size_t error_size) {
    if (!ValidPackageName(package_name) || user_id < 0 || (flags & (0x1 | 0x2)) == 0 ||
        (flags & ~(0x1 | 0x2)) != 0) {
        SetError(error, error_size, "invalid clearAppData arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->clearAppData(OptionalString(volume_uuid), package_name,
                                                  user_id, flags, ce_data_inode),
                           error, error_size);
}

extern "C" int32_t native_storage_restore_app_data_snapshot(
        const char* volume_uuid, const char* package_name, int32_t app_id, const char* se_info,
        int32_t user_id, int32_t snapshot_id, int32_t flags, char* error, size_t error_size) {
    if (!ValidPackageName(package_name) || !ValidRequiredString(se_info) || app_id < 0 ||
        user_id < 0 || snapshot_id < 0 || (flags & (0x1 | 0x2)) == 0 ||
        (flags & ~(0x1 | 0x2)) != 0) {
        SetError(error, error_size, "invalid restoreAppDataSnapshot arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->restoreAppDataSnapshot(OptionalString(volume_uuid),
                                                            package_name, app_id, se_info, user_id,
                                                            snapshot_id, flags),
                           error, error_size);
}

extern "C" int32_t native_storage_destroy_app_profiles(const char* package_name, char* error,
                                                       size_t error_size) {
    if (!ValidPackageName(package_name)) {
        SetError(error, error_size, "invalid destroyAppProfiles arguments");
        return -EINVAL;
    }
    const auto installd = GetInstalld(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->destroyAppProfiles(package_name), error, error_size);
}
