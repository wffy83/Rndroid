// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_shared_storage_backup/obb_io_adapter.h"

#include <arpa/inet.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <array>
#include <cinttypes>
#include <cstdio>
#include <cstring>
#include <deque>
#include <limits>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

constexpr size_t kTarBlock = 512;
constexpr size_t kTransferBuffer = 32 * 1024;
constexpr size_t kMaxRelativePath = 4095;

class ScopedFd final {
public:
    explicit ScopedFd(int fd = -1) : fd_(fd) {}
    ~ScopedFd() {
        if (fd_ >= 0) close(fd_);
    }
    ScopedFd(const ScopedFd&) = delete;
    ScopedFd& operator=(const ScopedFd&) = delete;
    ScopedFd(ScopedFd&& other) noexcept : fd_(other.release()) {}
    ScopedFd& operator=(ScopedFd&& other) noexcept {
        if (this != &other) reset(other.release());
        return *this;
    }
    int get() const { return fd_; }
    int release() {
        const int fd = fd_;
        fd_ = -1;
        return fd;
    }
    void reset(int fd = -1) {
        if (fd_ >= 0) close(fd_);
        fd_ = fd;
    }
    explicit operator bool() const { return fd_ >= 0; }

private:
    int fd_;
};

void SetError(char* error, size_t error_size, std::string_view message) {
    if (error == nullptr || error_size == 0) return;
    const size_t length = std::min(error_size - 1, message.size());
    memcpy(error, message.data(), length);
    error[length] = '\0';
}

int32_t FailErrno(std::string_view operation, char* error, size_t error_size) {
    const int saved_errno = errno;
    std::string message(operation);
    message.append(": ");
    message.append(strerror(saved_errno));
    SetError(error, error_size, message);
    return -saved_errno;
}

int32_t Fail(int32_t status, std::string_view message, char* error, size_t error_size) {
    SetError(error, error_size, message);
    return status;
}

bool ValidPackageName(const char* package_name) {
    if (package_name == nullptr || package_name[0] == '\0') return false;
    const std::string_view value(package_name);
    return value != "." && value != ".." && value.find('/') == std::string_view::npos &&
            value.find('\\') == std::string_view::npos;
}

bool SplitCanonicalRelativePath(const char* path, std::vector<std::string>* components) {
    if (path == nullptr || path[0] == '\0' || path[0] == '/' || components == nullptr) {
        return false;
    }
    const std::string_view value(path);
    if (value.size() > kMaxRelativePath) return false;
    size_t start = 0;
    while (start < value.size()) {
        const size_t slash = value.find('/', start);
        const size_t end = slash == std::string_view::npos ? value.size() : slash;
        const std::string_view component = value.substr(start, end - start);
        if (component.empty() || component == "." || component == "..") return false;
        components->emplace_back(component);
        if (slash == std::string_view::npos) break;
        start = slash + 1;
        if (start == value.size()) return false;
    }
    return !components->empty();
}

int32_t VerifyRootDirectory(int root_fd, char* error, size_t error_size) {
    if (root_fd < 0) return Fail(-EINVAL, "invalid OBB root descriptor", error, error_size);
    struct stat metadata {};
    if (TEMP_FAILURE_RETRY(fstat(root_fd, &metadata)) != 0) {
        return FailErrno("stat OBB root", error, error_size);
    }
    if (!S_ISDIR(metadata.st_mode)) {
        return Fail(-ENOTDIR, "OBB root descriptor is not a directory", error, error_size);
    }
    return 0;
}

int32_t WaitForFd(int fd, short events, int cancel_fd, char* error, size_t error_size) {
    if (fd < 0 || cancel_fd < 0) {
        return Fail(-EINVAL, "invalid OBB stream or cancellation descriptor", error, error_size);
    }
    struct pollfd descriptors[2] = {};
    descriptors[0].fd = cancel_fd;
    descriptors[0].events = POLLIN;
    descriptors[1].fd = fd;
    descriptors[1].events = events;
    for (;;) {
        const int result = poll(descriptors, 2, -1);
        if (result < 0 && errno == EINTR) continue;
        if (result < 0) return FailErrno("poll OBB stream", error, error_size);
        if ((descriptors[0].revents & (POLLIN | POLLHUP | POLLERR | POLLNVAL)) != 0) {
            return Fail(-ECANCELED, "OBB operation cancelled", error, error_size);
        }
        if ((descriptors[1].revents & POLLNVAL) != 0) {
            return Fail(-EBADF, "OBB stream descriptor became invalid", error, error_size);
        }
        if ((descriptors[1].revents & (events | POLLHUP | POLLERR)) != 0) return 0;
    }
}

int32_t WriteAll(int fd, const void* data, size_t size, int cancel_fd, char* error,
                 size_t error_size) {
    const auto* cursor = static_cast<const uint8_t*>(data);
    while (size > 0) {
        const int32_t wait = WaitForFd(fd, POLLOUT, cancel_fd, error, error_size);
        if (wait != 0) return wait;
        const ssize_t written = TEMP_FAILURE_RETRY(write(fd, cursor, size));
        if (written < 0) return FailErrno("write OBB stream", error, error_size);
        if (written == 0) return Fail(-EIO, "zero-byte OBB stream write", error, error_size);
        cursor += written;
        size -= static_cast<size_t>(written);
    }
    return 0;
}

int32_t ReadExact(int fd, void* data, size_t size, int cancel_fd, char* error, size_t error_size) {
    auto* cursor = static_cast<uint8_t*>(data);
    while (size > 0) {
        const int32_t wait = WaitForFd(fd, POLLIN, cancel_fd, error, error_size);
        if (wait != 0) return wait;
        const ssize_t count = TEMP_FAILURE_RETRY(read(fd, cursor, size));
        if (count < 0) return FailErrno("read OBB restore stream", error, error_size);
        if (count == 0) {
            return Fail(-ENODATA, "truncated OBB restore stream", error, error_size);
        }
        cursor += count;
        size -= static_cast<size_t>(count);
    }
    return 0;
}

int32_t DiscardPayload(int input_fd, uint64_t size, int cancel_fd, char* error, size_t error_size) {
    std::array<uint8_t, kTransferBuffer> buffer{};
    uint64_t remaining = size;
    while (remaining > 0) {
        const size_t requested = std::min<uint64_t>(remaining, buffer.size());
        const int32_t result =
                ReadExact(input_fd, buffer.data(), requested, cancel_fd, error, error_size);
        if (result != 0) return result;
        remaining -= requested;
    }
    return 0;
}

int32_t DiscardAfterFailure(int32_t failure, std::string_view failure_message, int input_fd,
                            uint64_t size, int cancel_fd, char* error, size_t error_size) {
    std::array<char, 256> discard_error{};
    const int32_t discard =
            DiscardPayload(input_fd, size, cancel_fd, discard_error.data(), discard_error.size());
    if (discard != 0) {
        SetError(error, error_size, discard_error.data());
        return discard;
    }
    SetError(error, error_size, failure_message);
    return failure;
}

int32_t WriteChunk(int output_fd, const void* data, size_t size, int cancel_fd, char* error,
                   size_t error_size) {
    if (size > std::numeric_limits<uint32_t>::max()) {
        return Fail(-EOVERFLOW, "OBB tar chunk exceeds uint32", error, error_size);
    }
    const uint32_t network_size = htonl(static_cast<uint32_t>(size));
    int32_t result =
            WriteAll(output_fd, &network_size, sizeof(network_size), cancel_fd, error, error_size);
    if (result == 0 && size != 0) {
        result = WriteAll(output_fd, data, size, cancel_fd, error, error_size);
    }
    return result;
}

int32_t WriteEndOfData(int output_fd, int cancel_fd, char* error, size_t error_size) {
    return WriteChunk(output_fd, nullptr, 0, cancel_fd, error, error_size);
}

void CalculateTarChecksum(std::array<uint8_t, kTarBlock>* header) {
    memset(header->data() + 148, ' ', 8);
    uint16_t sum = 0;
    for (uint8_t byte : *header) sum += byte;
    snprintf(reinterpret_cast<char*>(header->data() + 148), 8, "%06o", sum);
    (*header)[154] = '\0';
    (*header)[155] = ' ';
}

int PaxEntryLength(std::string_view key, std::string_view value) {
    int length = static_cast<int>(key.size() + value.size() + 4);
    for (;;) {
        int digits = 1;
        for (int n = length; n >= 10; n /= 10) ++digits;
        const int corrected = static_cast<int>(key.size() + value.size() + digits + 3);
        if (corrected == length) return length;
        length = corrected;
    }
}

void AppendPaxEntry(std::string_view key, std::string_view value, std::string* output) {
    const int length = PaxEntryLength(key, value);
    output->append(std::to_string(length));
    output->push_back(' ');
    output->append(key);
    output->push_back('=');
    output->append(value);
    output->push_back('\n');
}

std::string LeafName(std::string_view path) {
    const size_t slash = path.rfind('/');
    return std::string(slash == std::string_view::npos ? path : path.substr(slash + 1));
}

void CopyField(std::array<uint8_t, kTarBlock>* header, size_t offset, size_t capacity,
               std::string_view value) {
    memcpy(header->data() + offset, value.data(), std::min(capacity, value.size()));
}

std::array<uint8_t, kTarBlock> BaseTarHeader(const struct stat& metadata, uint8_t type) {
    std::array<uint8_t, kTarBlock> header{};
    memcpy(header.data() + 257, "ustar", 5);
    memcpy(header.data() + 263, "00", 2);
    snprintf(reinterpret_cast<char*>(header.data() + 100), 8, "%06o ", metadata.st_mode & ~S_IFMT);
    snprintf(reinterpret_cast<char*>(header.data() + 108), 8, "0%lo",
             static_cast<unsigned long>(metadata.st_uid));
    snprintf(reinterpret_cast<char*>(header.data() + 116), 8, "0%lo",
             static_cast<unsigned long>(metadata.st_gid));
    snprintf(reinterpret_cast<char*>(header.data() + 124), 12, "%011llo",
             type == '5' ? 0LL : static_cast<long long>(metadata.st_size));
    snprintf(reinterpret_cast<char*>(header.data() + 136), 12, "%0lo",
             static_cast<unsigned long>(metadata.st_mtime));
    header[156] = type;
    return header;
}

int32_t WriteTarFileFromFd(int file_fd, const struct stat& metadata, std::string_view package_name,
                           std::string_view relative_path, int output_fd, int cancel_fd,
                           char* error, size_t error_size) {
    if (!S_ISREG(metadata.st_mode) || metadata.st_size < 0) {
        return Fail(-EINVAL, "non-regular OBB reached tar writer", error, error_size);
    }
    const std::string prefix = "apps/" + std::string(package_name) + "/obb";
    const std::string full_path = prefix + "/" + std::string(relative_path);
    bool extended = prefix.size() >= 155 || relative_path.size() >= 100 ||
            static_cast<uint64_t>(metadata.st_size) > 077777777777ULL;
    if (!extended) {
        extended = std::any_of(full_path.begin(), full_path.end(),
                               [](unsigned char value) { return (value & 0x80) != 0; });
    }

    auto header = BaseTarHeader(metadata, '0');
    if (full_path.size() > 100) {
        CopyField(&header, 0, 100, relative_path);
        CopyField(&header, 345, 155, prefix);
    } else {
        CopyField(&header, 0, 100, full_path);
    }

    if (extended) {
        std::string pax;
        AppendPaxEntry("size", std::to_string(metadata.st_size), &pax);
        AppendPaxEntry("path", full_path, &pax);
        if (pax.size() > kTransferBuffer - kTarBlock * 2) {
            return Fail(-ENAMETOOLONG, "OBB PAX header is too large", error, error_size);
        }
        auto pax_header = header;
        memset(pax_header.data(), 0, 100);
        CopyField(&pax_header, 0, 100, "PaxHeader/" + LeafName(full_path));
        memset(pax_header.data() + 345, 0, 155);
        CopyField(&pax_header, 345, 155, prefix);
        pax_header[156] = 'x';
        memset(pax_header.data() + 124, 0, 12);
        snprintf(reinterpret_cast<char*>(pax_header.data() + 124), 12, "%011o",
                 static_cast<unsigned int>(pax.size()));
        CalculateTarChecksum(&pax_header);
        int32_t result = WriteChunk(output_fd, pax_header.data(), pax_header.size(), cancel_fd,
                                    error, error_size);
        if (result != 0) return result;
        std::vector<uint8_t> padded_pax((pax.size() + kTarBlock - 1) / kTarBlock * kTarBlock);
        memcpy(padded_pax.data(), pax.data(), pax.size());
        result = WriteChunk(output_fd, padded_pax.data(), padded_pax.size(), cancel_fd, error,
                            error_size);
        if (result != 0) return result;
    }

    CalculateTarChecksum(&header);
    int32_t result =
            WriteChunk(output_fd, header.data(), header.size(), cancel_fd, error, error_size);
    if (result != 0) return result;

    std::array<uint8_t, kTransferBuffer> buffer{};
    uint64_t remaining = static_cast<uint64_t>(metadata.st_size);
    while (remaining > 0) {
        const size_t requested = std::min<uint64_t>(remaining, buffer.size());
        result = ReadExact(file_fd, buffer.data(), requested, cancel_fd, error, error_size);
        if (result != 0) return result;
        remaining -= requested;
        size_t emitted = requested;
        if (remaining == 0 && emitted % kTarBlock != 0) {
            const size_t padding = kTarBlock - emitted % kTarBlock;
            memset(buffer.data() + emitted, 0, padding);
            emitted += padding;
        }
        result = WriteChunk(output_fd, buffer.data(), emitted, cancel_fd, error, error_size);
        if (result != 0) return result;
    }
    return 0;
}

struct DirectoryWork {
    ScopedFd fd;
    std::string relative_path;
};

int32_t BackupTree(int root_fd, int output_fd, const char* package_name, int cancel_fd, char* error,
                   size_t error_size) {
    ScopedFd root_dup(TEMP_FAILURE_RETRY(fcntl(root_fd, F_DUPFD_CLOEXEC, 0)));
    if (!root_dup) return FailErrno("duplicate OBB root", error, error_size);
    std::deque<DirectoryWork> directories;
    directories.push_back({std::move(root_dup), std::string()});

    while (!directories.empty()) {
        DirectoryWork directory = std::move(directories.front());
        directories.pop_front();
        const int scan_fd = TEMP_FAILURE_RETRY(fcntl(directory.fd.get(), F_DUPFD_CLOEXEC, 0));
        if (scan_fd < 0) return FailErrno("duplicate OBB scan directory", error, error_size);
        DIR* stream = fdopendir(scan_fd);
        if (stream == nullptr) {
            close(scan_fd);
            return FailErrno("open OBB scan directory", error, error_size);
        }
        errno = 0;
        while (dirent* entry = readdir(stream)) {
            const std::string_view name(entry->d_name);
            if (name == "." || name == "..") continue;
            struct stat before {};
            if (TEMP_FAILURE_RETRY(fstatat(directory.fd.get(), entry->d_name, &before,
                                           AT_SYMLINK_NOFOLLOW)) != 0) {
                const int status = FailErrno("stat OBB entry", error, error_size);
                closedir(stream);
                return status;
            }
            if (S_ISLNK(before.st_mode)) continue;
            std::string relative = directory.relative_path.empty()
                    ? std::string(name)
                    : directory.relative_path + "/" + std::string(name);
            if (relative.size() > kMaxRelativePath) {
                closedir(stream);
                return Fail(-ENAMETOOLONG, "OBB relative path exceeds API-34 path limit", error,
                            error_size);
            }
            if (S_ISDIR(before.st_mode)) {
                ScopedFd child(TEMP_FAILURE_RETRY(
                        openat(directory.fd.get(), entry->d_name,
                               O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)));
                if (!child) {
                    const int status = FailErrno("open OBB child directory", error, error_size);
                    closedir(stream);
                    return status;
                }
                struct stat after {};
                if (TEMP_FAILURE_RETRY(fstat(child.get(), &after)) != 0 ||
                    before.st_dev != after.st_dev || before.st_ino != after.st_ino ||
                    !S_ISDIR(after.st_mode)) {
                    closedir(stream);
                    return Fail(-ESTALE, "OBB directory changed during backup", error, error_size);
                }
                directories.push_back({std::move(child), std::move(relative)});
            } else if (S_ISREG(before.st_mode)) {
                ScopedFd file(TEMP_FAILURE_RETRY(openat(directory.fd.get(), entry->d_name,
                                                        O_RDONLY | O_CLOEXEC | O_NOFOLLOW)));
                if (!file) {
                    const int status = FailErrno("open OBB backup file", error, error_size);
                    closedir(stream);
                    return status;
                }
                struct stat after {};
                if (TEMP_FAILURE_RETRY(fstat(file.get(), &after)) != 0 ||
                    before.st_dev != after.st_dev || before.st_ino != after.st_ino ||
                    !S_ISREG(after.st_mode)) {
                    closedir(stream);
                    return Fail(-ESTALE, "OBB file changed during backup", error, error_size);
                }
                const int32_t result = WriteTarFileFromFd(file.get(), after, package_name, relative,
                                                          output_fd, cancel_fd, error, error_size);
                if (result != 0) {
                    closedir(stream);
                    return result;
                }
            }
            errno = 0;
        }
        const int scan_errno = errno;
        closedir(stream);
        if (scan_errno != 0) {
            errno = scan_errno;
            return FailErrno("read OBB directory", error, error_size);
        }
    }
    return 0;
}

int32_t OpenOrCreateParentDirectories(int root_fd, const std::vector<std::string>& components,
                                      ScopedFd* parent, char* error, size_t error_size) {
    parent->reset(TEMP_FAILURE_RETRY(fcntl(root_fd, F_DUPFD_CLOEXEC, 0)));
    if (!*parent) return FailErrno("duplicate OBB restore root", error, error_size);
    for (size_t index = 0; index + 1 < components.size(); ++index) {
        const std::string& component = components[index];
        ScopedFd child(TEMP_FAILURE_RETRY(openat(parent->get(), component.c_str(),
                                                 O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)));
        if (!child && errno == ENOENT) {
            if (TEMP_FAILURE_RETRY(mkdirat(parent->get(), component.c_str(), 0777)) != 0 &&
                errno != EEXIST) {
                return FailErrno("create OBB restore parent", error, error_size);
            }
            child.reset(
                    TEMP_FAILURE_RETRY(openat(parent->get(), component.c_str(),
                                              O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)));
        }
        if (!child) return FailErrno("open OBB restore parent", error, error_size);
        parent->reset(child.release());
    }
    return 0;
}

int32_t RestoreDirectory(int parent_fd, const std::string& leaf, int cancel_fd, char* error,
                         size_t error_size) {
    // Directory entries carry no payload, so use a zero-time cancellation probe before mutation.
    struct pollfd cancellation {};
    cancellation.fd = cancel_fd;
    cancellation.events = POLLIN;
    const int cancellation_result = TEMP_FAILURE_RETRY(poll(&cancellation, 1, 0));
    if (cancellation_result < 0) {
        return FailErrno("poll OBB directory cancellation", error, error_size);
    }
    if (cancellation_result > 0) {
        return Fail(-ECANCELED, "OBB operation cancelled", error, error_size);
    }
    if (TEMP_FAILURE_RETRY(mkdirat(parent_fd, leaf.c_str(), 0777)) != 0 && errno != EEXIST) {
        return FailErrno("create OBB restore directory", error, error_size);
    }
    ScopedFd directory(TEMP_FAILURE_RETRY(
            openat(parent_fd, leaf.c_str(), O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)));
    if (!directory) return FailErrno("open OBB restore directory", error, error_size);
    return 0;
}

int32_t RestoreRegularFile(int parent_fd, int input_fd, const std::string& leaf,
                           const NativeObbRestoreMetadata& metadata, int cancel_fd, char* error,
                           size_t error_size) {
    char temporary_name[96] = {};
    snprintf(temporary_name, sizeof(temporary_name), ".obb-restore-%" PRIu64 ".tmp",
             metadata.operation_id);
    // A process death may leave this exact operation-scoped partial behind.  `unlinkat` never
    // follows it, and active duplicate tokens are rejected by the Rust authority.
    if (TEMP_FAILURE_RETRY(unlinkat(parent_fd, temporary_name, 0)) != 0 && errno != ENOENT) {
        const int saved_errno = errno;
        const std::string message =
                "remove stale partial OBB restore: " + std::string(strerror(saved_errno));
        return DiscardAfterFailure(-saved_errno, message, input_fd, metadata.size, cancel_fd, error,
                                   error_size);
    }
    ScopedFd output(
            TEMP_FAILURE_RETRY(openat(parent_fd, temporary_name,
                                      O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600)));
    if (!output) {
        const int saved_errno = errno;
        const std::string message =
                "create partial OBB restore: " + std::string(strerror(saved_errno));
        return DiscardAfterFailure(-saved_errno, message, input_fd, metadata.size, cancel_fd, error,
                                   error_size);
    }

    int32_t result = 0;
    std::array<uint8_t, kTransferBuffer> buffer{};
    uint64_t remaining = metadata.size;
    while (remaining > 0) {
        const size_t requested = std::min<uint64_t>(remaining, buffer.size());
        const int32_t read_result =
                ReadExact(input_fd, buffer.data(), requested, cancel_fd, error, error_size);
        if (read_result != 0) {
            result = read_result;
            break;
        }
        if (result == 0) {
            const int32_t write_result =
                    WriteAll(output.get(), buffer.data(), requested, cancel_fd, error, error_size);
            if (write_result == -ECANCELED) {
                result = write_result;
                break;
            }
            if (write_result != 0) {
                // Match FullBackup.restoreFile: delete the partial, then continue consuming this
                // archive segment so Backup can parse the next tar entry.
                result = write_result;
                output.reset();
                TEMP_FAILURE_RETRY(unlinkat(parent_fd, temporary_name, 0));
            }
        }
        remaining -= requested;
    }
    if (result == 0 && TEMP_FAILURE_RETRY(fsync(output.get())) != 0) {
        result = FailErrno("fsync partial OBB restore", error, error_size);
    }
    output.reset();
    if (result == 0) {
        struct pollfd cancellation {};
        cancellation.fd = cancel_fd;
        cancellation.events = POLLIN;
        const int cancellation_result = TEMP_FAILURE_RETRY(poll(&cancellation, 1, 0));
        if (cancellation_result < 0) {
            result = FailErrno("poll OBB commit cancellation", error, error_size);
        } else if (cancellation_result > 0) {
            result = Fail(-ECANCELED, "OBB operation cancelled before commit", error, error_size);
        }
    }
    if (result == 0 &&
        TEMP_FAILURE_RETRY(renameat(parent_fd, temporary_name, parent_fd, leaf.c_str())) != 0) {
        result = FailErrno("commit OBB restore", error, error_size);
    }
    if (result == 0 && TEMP_FAILURE_RETRY(fsync(parent_fd)) != 0) {
        result = FailErrno("fsync OBB restore parent", error, error_size);
    }
    if (result != 0) {
        TEMP_FAILURE_RETRY(unlinkat(parent_fd, temporary_name, 0));
    }
    return result;
}

} // namespace

extern "C" int32_t native_obb_finish_empty_backup(int32_t output_fd, int32_t cancel_fd, char* error,
                                                  size_t error_size) {
    if (output_fd < 0 || cancel_fd < 0) {
        return Fail(-EINVAL, "invalid empty OBB backup descriptors", error, error_size);
    }
    return WriteEndOfData(output_fd, cancel_fd, error, error_size);
}

extern "C" int32_t native_obb_backup_tree(int32_t root_fd, int32_t output_fd,
                                          const char* package_name, int32_t cancel_fd, char* error,
                                          size_t error_size) {
    if (output_fd < 0 || cancel_fd < 0 || !ValidPackageName(package_name)) {
        return Fail(-EINVAL, "invalid OBB backup request", error, error_size);
    }
    int32_t result = VerifyRootDirectory(root_fd, error, error_size);
    if (result == 0) {
        result = BackupTree(root_fd, output_fd, package_name, cancel_fd, error, error_size);
    }
    // API 34 writes a four-byte zero EOD marker from `finally`, including ordinary I/O failure.
    // Preserve the original failure if finalization also fails.
    char finalize_error[256] = {};
    const int32_t finalize =
            WriteEndOfData(output_fd, cancel_fd, finalize_error, sizeof(finalize_error));
    if (result == 0 && finalize != 0) {
        SetError(error, error_size, finalize_error);
        result = finalize;
    }
    return result;
}

extern "C" int32_t native_obb_discard_restore_payload(int32_t input_fd, uint64_t size,
                                                      int32_t cancel_fd, char* error,
                                                      size_t error_size) {
    if (input_fd < 0 || cancel_fd < 0) {
        return Fail(-EINVAL, "invalid OBB discard descriptors", error, error_size);
    }
    return DiscardPayload(input_fd, size, cancel_fd, error, error_size);
}

extern "C" int32_t native_obb_restore_file(int32_t root_fd, int32_t input_fd,
                                           const char* relative_path,
                                           const struct NativeObbRestoreMetadata* metadata,
                                           int32_t cancel_fd, char* error, size_t error_size) {
    if (input_fd < 0 || cancel_fd < 0 || metadata == nullptr || metadata->operation_id == 0 ||
        (metadata->file_type != NATIVE_OBB_TYPE_FILE &&
         metadata->file_type != NATIVE_OBB_TYPE_DIRECTORY) ||
        (metadata->file_type == NATIVE_OBB_TYPE_DIRECTORY && metadata->size != 0)) {
        return Fail(-EINVAL, "invalid OBB restore request", error, error_size);
    }
    int32_t result = VerifyRootDirectory(root_fd, error, error_size);
    if (result != 0) return result;
    std::vector<std::string> components;
    if (!SplitCanonicalRelativePath(relative_path, &components)) {
        return Fail(-EINVAL, "non-canonical OBB restore path", error, error_size);
    }
    ScopedFd parent;
    result = OpenOrCreateParentDirectories(root_fd, components, &parent, error, error_size);
    if (result != 0) {
        if (metadata->file_type == NATIVE_OBB_TYPE_DIRECTORY) return result;
        const std::string parent_error = error == nullptr ? std::string() : std::string(error);
        return DiscardAfterFailure(result, parent_error, input_fd, metadata->size, cancel_fd, error,
                                   error_size);
    }
    const std::string& leaf = components.back();
    if (metadata->file_type == NATIVE_OBB_TYPE_DIRECTORY) {
        return RestoreDirectory(parent.get(), leaf, cancel_fd, error, error_size);
    }
    // API 34 passes mode=-1 for shared storage.  Archived mode/mtime stay in the typed request but
    // are intentionally not applied here; applying them would change observable platform policy.
    return RestoreRegularFile(parent.get(), input_fd, leaf, *metadata, cancel_fd, error,
                              error_size);
}
