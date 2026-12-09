// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_package/native_library_helper_bridge.h"

#include <androidfw/ApkParsing.h>
#include <androidfw/ZipFileRO.h>
#include <androidfw/ZipUtils.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <linux/fs.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>
#include <utils/Log.h>
#include <zlib.h>

#if defined(__ANDROID__)
#include <selinux/android.h>
#endif

#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

namespace {

using android::ZipEntryRO;
using android::ZipFileRO;

constexpr char kRenderScriptBitcodeSuffix[] = ".bc";
constexpr char kTemporaryFilePattern[] = "/tmp.XXXXXX";

void SetError(char* buffer, size_t size, const std::string& message) {
    if (buffer != nullptr && size != 0) {
        std::snprintf(buffer, size, "%s", message.c_str());
    }
}

class NativeLibrariesIterator final {
public:
    static std::unique_ptr<NativeLibrariesIterator> Create(ZipFileRO* zip_file, bool debuggable) {
        void* cookie = nullptr;
        if (!zip_file->startIteration(&cookie, APK_LIB.data(), nullptr)) {
            return nullptr;
        }
        return std::unique_ptr<NativeLibrariesIterator>(
                new NativeLibrariesIterator(zip_file, debuggable, cookie));
    }

    ~NativeLibrariesIterator() { zip_file_->endIteration(cookie_); }

    ZipEntryRO Next() {
        ZipEntryRO entry = nullptr;
        while ((entry = zip_file_->nextEntry(cookie_)) != nullptr) {
            if (zip_file_->getEntryFileName(entry, file_name_, sizeof(file_name_))) {
                continue;
            }
            const char* last_slash =
                    android::util::ValidLibraryPathLastSlash(file_name_, false, debuggable_);
            if (last_slash != nullptr) {
                last_slash_ = last_slash;
                return entry;
            }
        }
        return nullptr;
    }

    const char* file_name() const { return file_name_; }
    const char* last_slash() const { return last_slash_; }

private:
    NativeLibrariesIterator(ZipFileRO* zip_file, bool debuggable, void* cookie)
          : zip_file_(zip_file), debuggable_(debuggable), cookie_(cookie) {
        file_name_[0] = '\0';
    }

    ZipFileRO* const zip_file_;
    const bool debuggable_;
    void* cookie_;
    char file_name_[PATH_MAX];
    const char* last_slash_ = nullptr;
};

std::unique_ptr<ZipFileRO> OpenApk(const char* apk_path, char* error_buffer,
                                   size_t error_buffer_size) {
    if (apk_path == nullptr || apk_path[0] == '\0') {
        SetError(error_buffer, error_buffer_size, "empty APK path");
        return nullptr;
    }
    std::unique_ptr<ZipFileRO> zip(ZipFileRO::open(apk_path));
    if (zip == nullptr) {
        SetError(error_buffer, error_buffer_size, std::string("unable to open APK ") + apk_path);
    }
    return zip;
}

bool IsFileDifferent(const char* path, uint32_t size, time_t modified_time, uint32_t expected_crc,
                     struct stat64* status) {
    if (lstat64(path, status) < 0 || !S_ISREG(status->st_mode) ||
        static_cast<uint64_t>(status->st_size) != static_cast<uint64_t>(size) ||
        static_cast<time_t>(status->st_mtime) != modified_time) {
        return true;
    }
    const int fd = TEMP_FAILURE_RETRY(open(path, O_RDONLY | O_CLOEXEC));
    if (fd < 0) {
        return true;
    }
    uLong crc = crc32(0L, Z_NULL, 0);
    unsigned char buffer[16384];
    ssize_t bytes;
    while ((bytes = TEMP_FAILURE_RETRY(read(fd, buffer, sizeof(buffer)))) > 0) {
        crc = crc32(crc, buffer, bytes);
    }
    close(fd);
    return bytes < 0 || crc != static_cast<uLong>(expected_crc);
}

int32_t CopyFileIfChanged(ZipFileRO* zip_file, ZipEntryRO entry, const char* file_name,
                          const char* native_library_directory, bool extract_native_libs,
                          char* error_buffer, size_t error_buffer_size) {
    uint16_t method = 0;
    uint32_t uncompressed_length = 0;
    uint32_t zip_time = 0;
    uint32_t crc = 0;
    off64_t offset = 0;
    if (!zip_file->getEntryInfo(entry, &method, &uncompressed_length, nullptr, &offset, &zip_time,
                                &crc)) {
        SetError(error_buffer, error_buffer_size, "could not read native-library ZIP entry");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    if (!extract_native_libs) {
        if (method != ZipFileRO::kCompressStored) {
            SetError(error_buffer, error_buffer_size,
                     std::string("native library is compressed: ") + file_name);
            return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
        }
        // NativeLibraryHelper requires the stored ZIP entry's mmap offset to match the running
        // process page size. `getpagesize()` is the POSIX/Bionic authority on both Android and
        // host builds; do not substitute a target-specific constant for a host-side check.
        if (offset % getpagesize() != 0) {
            SetError(error_buffer, error_buffer_size,
                     std::string("native library is not page aligned: ") + file_name);
            return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
        }
        return NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED;
    }
    if (native_library_directory == nullptr || native_library_directory[0] == '\0') {
        SetError(error_buffer, error_buffer_size, "empty native-library destination");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }

    const std::string destination = std::string(native_library_directory) + "/" + file_name;
    struct tm zip_tm {};
    android::ZipUtils::zipTimeToTimespec(zip_time, &zip_tm);
    const time_t modified_time = mktime(&zip_tm);
    struct stat64 status {};
    if (!IsFileDifferent(destination.c_str(), uncompressed_length, modified_time, crc, &status)) {
        return NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED;
    }

    std::string temporary = std::string(native_library_directory) + kTemporaryFilePattern;
    std::vector<char> temporary_path(temporary.begin(), temporary.end());
    temporary_path.push_back('\0');
    const int fd = mkstemp(temporary_path.data());
    if (fd < 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("could not create native-library temporary file: ") + strerror(errno));
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_CONTAINER_ERROR;
    }

    unsigned int flags = 0;
    if (ioctl(fd, FS_IOC_GETFLAGS, &flags) == 0 && (flags & FS_COMPR_FL) == 0) {
        flags |= FS_COMPR_FL;
        ioctl(fd, FS_IOC_SETFLAGS, &flags);
    }
    if (!zip_file->uncompressEntry(entry, fd)) {
        close(fd);
        unlink(temporary_path.data());
        SetError(error_buffer, error_buffer_size,
                 std::string("failed to extract native library ") + file_name);
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_CONTAINER_ERROR;
    }
    if (fsync(fd) < 0) {
        const int saved_errno = errno;
        close(fd);
        unlink(temporary_path.data());
        SetError(error_buffer, error_buffer_size,
                 std::string("failed to fsync native library: ") + strerror(saved_errno));
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
    close(fd);

    struct timeval times[2]{};
    times[0].tv_sec = status.st_atime;
    times[1].tv_sec = modified_time;
    if (utimes(temporary_path.data(), times) < 0 || chmod(temporary_path.data(), 0755) < 0 ||
        rename(temporary_path.data(), destination.c_str()) < 0) {
        const int saved_errno = errno;
        unlink(temporary_path.data());
        SetError(error_buffer, error_buffer_size,
                 std::string("failed to publish native library: ") + strerror(saved_errno));
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_CONTAINER_ERROR;
    }
    return NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED;
}

} // namespace

extern "C" int32_t native_package_find_supported_abi(const char* apk_path,
                                                     const char* const* supported_abis,
                                                     size_t supported_abi_count, bool debuggable,
                                                     char* error_buffer, size_t error_buffer_size) {
    if (supported_abi_count != 0 && supported_abis == nullptr) {
        SetError(error_buffer, error_buffer_size, "missing supported ABI array");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
    auto zip = OpenApk(apk_path, error_buffer, error_buffer_size);
    if (zip == nullptr) {
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    auto iterator = NativeLibrariesIterator::Create(zip.get(), debuggable);
    if (iterator == nullptr) {
        SetError(error_buffer, error_buffer_size, "could not iterate APK native libraries");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    int32_t status = NATIVE_PACKAGE_LIB_NO_NATIVE_LIBRARIES;
    while (iterator->Next() != nullptr) {
        if (status == NATIVE_PACKAGE_LIB_NO_NATIVE_LIBRARIES) {
            status = NATIVE_PACKAGE_LIB_INSTALL_FAILED_NO_MATCHING_ABIS;
        }
        const char* abi = iterator->file_name() + APK_LIB_LEN;
        const size_t abi_length = iterator->last_slash() - abi;
        for (size_t index = 0; index < supported_abi_count; ++index) {
            if (supported_abis[index] != nullptr && strlen(supported_abis[index]) == abi_length &&
                strncmp(abi, supported_abis[index], abi_length) == 0 &&
                (status < 0 || static_cast<int32_t>(index) < status)) {
                status = static_cast<int32_t>(index);
            }
        }
    }
    return status;
}

extern "C" int32_t native_package_copy_native_binaries(const char* apk_path,
                                                       const char* native_library_directory,
                                                       const char* abi, bool extract_native_libs,
                                                       bool debuggable, char* error_buffer,
                                                       size_t error_buffer_size) {
    if (abi == nullptr || abi[0] == '\0') {
        SetError(error_buffer, error_buffer_size, "empty selected ABI");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
    auto zip = OpenApk(apk_path, error_buffer, error_buffer_size);
    if (zip == nullptr) {
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    auto iterator = NativeLibrariesIterator::Create(zip.get(), debuggable);
    if (iterator == nullptr) {
        SetError(error_buffer, error_buffer_size, "could not iterate APK native libraries");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    ZipEntryRO entry = nullptr;
    while ((entry = iterator->Next()) != nullptr) {
        const char* entry_abi = iterator->file_name() + APK_LIB_LEN;
        const size_t entry_abi_length = iterator->last_slash() - entry_abi;
        if (strlen(abi) != entry_abi_length || strncmp(entry_abi, abi, entry_abi_length) != 0) {
            continue;
        }
        const int32_t result = CopyFileIfChanged(zip.get(), entry, iterator->last_slash() + 1,
                                                 native_library_directory, extract_native_libs,
                                                 error_buffer, error_buffer_size);
        if (result != NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED) {
            return result;
        }
    }
    return NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED;
}

extern "C" int32_t native_package_prepare_native_library_directory(const char* path,
                                                                   char* error_buffer,
                                                                   size_t error_buffer_size) {
    if (path == nullptr || path[0] == '\0') {
        SetError(error_buffer, error_buffer_size, "empty native-library directory");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
    struct stat status {};
    if (lstat(path, &status) == 0 && !S_ISDIR(status.st_mode)) {
        if (unlink(path) < 0) {
            SetError(error_buffer, error_buffer_size,
                     std::string("could not replace native-library path: ") + strerror(errno));
            return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
        }
    }
    if (lstat(path, &status) < 0) {
        if (errno != ENOENT || mkdir(path, 0755) < 0) {
            SetError(error_buffer, error_buffer_size,
                     std::string("could not create native-library directory: ") + strerror(errno));
            return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
        }
    }
    if (chmod(path, 0755) < 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("could not chmod native-library directory: ") + strerror(errno));
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
#if defined(__ANDROID__)
    if (selinux_android_restorecon(path, 0) < 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("could not restore native-library label: ") + strerror(errno));
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR;
    }
#endif
    return NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED;
}

extern "C" int32_t native_package_has_renderscript_bitcode(const char* apk_path, char* error_buffer,
                                                           size_t error_buffer_size) {
    auto zip = OpenApk(apk_path, error_buffer, error_buffer_size);
    if (zip == nullptr) {
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    void* cookie = nullptr;
    if (!zip->startIteration(&cookie, nullptr, kRenderScriptBitcodeSuffix)) {
        SetError(error_buffer, error_buffer_size, "could not scan APK RenderScript entries");
        return NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK;
    }
    char file_name[PATH_MAX];
    ZipEntryRO entry = nullptr;
    while ((entry = zip->nextEntry(cookie)) != nullptr) {
        if (zip->getEntryFileName(entry, file_name, sizeof(file_name))) {
            continue;
        }
        const char* last_slash = strrchr(file_name, '/');
        const char* base_name = last_slash == nullptr ? file_name : last_slash + 1;
        if (android::util::isFilenameSafe(base_name)) {
            zip->endIteration(cookie);
            return 1;
        }
    }
    zip->endIteration(cookie);
    return 0;
}
