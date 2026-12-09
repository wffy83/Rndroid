// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_shared_storage_backup/obb_io_adapter.h"

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

#include <array>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

namespace {

class Fd final {
public:
    explicit Fd(int fd = -1) : fd_(fd) {}
    ~Fd() {
        if (fd_ >= 0) close(fd_);
    }
    Fd(const Fd&) = delete;
    Fd& operator=(const Fd&) = delete;
    int get() const { return fd_; }

private:
    int fd_;
};

void WriteAll(int fd, const void* bytes, size_t size) {
    const auto* cursor = static_cast<const uint8_t*>(bytes);
    while (size > 0) {
        const ssize_t count = write(fd, cursor, size);
        assert(count > 0);
        cursor += count;
        size -= static_cast<size_t>(count);
    }
}

std::vector<uint8_t> ReadAll(int fd) {
    std::vector<uint8_t> bytes;
    std::array<uint8_t, 4096> buffer{};
    for (;;) {
        const ssize_t count = read(fd, buffer.data(), buffer.size());
        if (count == 0) break;
        assert(count > 0);
        bytes.insert(bytes.end(), buffer.begin(), buffer.begin() + count);
    }
    return bytes;
}

std::string ReadFileAt(int root, const char* path) {
    Fd file(openat(root, path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    assert(file.get() >= 0);
    const std::vector<uint8_t> bytes = ReadAll(file.get());
    return std::string(bytes.begin(), bytes.end());
}

NativeObbRestoreMetadata FileMetadata(uint64_t operation, uint64_t size) {
    NativeObbRestoreMetadata metadata{};
    metadata.operation_id = operation;
    metadata.size = size;
    metadata.file_type = NATIVE_OBB_TYPE_FILE;
    metadata.mode = 0644;
    metadata.modified_time_seconds = 123;
    return metadata;
}

} // namespace

int main() {
    char root_template[] = "/tmp/native-obb-adapter-XXXXXX";
    char* root_path = mkdtemp(root_template);
    assert(root_path != nullptr);
    Fd root(open(root_path, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW));
    assert(root.get() >= 0);

    int cancel_pair[2] = {-1, -1};
    assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, cancel_pair) == 0);
    Fd cancel_read(cancel_pair[0]);
    Fd cancel_write(cancel_pair[1]);
    std::array<char, 512> error{};

    int input_pipe[2] = {-1, -1};
    assert(pipe2(input_pipe, O_CLOEXEC) == 0);
    Fd input(input_pipe[0]);
    {
        Fd input_write(input_pipe[1]);
        WriteAll(input_write.get(), "obb", 3);
    }
    NativeObbRestoreMetadata metadata = FileMetadata(1, 3);
    assert(native_obb_restore_file(root.get(), input.get(), "nested/main.obb", &metadata,
                                   cancel_read.get(), error.data(), error.size()) == 0);
    assert(ReadFileAt(root.get(), "nested/main.obb") == "obb");

    // Canonical path and every no-follow component are both enforced.
    assert(native_obb_restore_file(root.get(), input.get(), "../escape", &metadata,
                                   cancel_read.get(), error.data(), error.size()) == -EINVAL);
    assert(symlinkat("/tmp", root.get(), "escape") == 0);
    int escape_pipe[2] = {-1, -1};
    assert(pipe2(escape_pipe, O_CLOEXEC) == 0);
    Fd escape_input(escape_pipe[0]);
    Fd escape_write(escape_pipe[1]);
    WriteAll(escape_write.get(), "obbx", 4);
    assert(native_obb_restore_file(root.get(), escape_input.get(), "escape/leak.obb", &metadata,
                                   cancel_read.get(), error.data(), error.size()) < 0);
    char escape_remaining = '\0';
    assert(read(escape_input.get(), &escape_remaining, 1) == 1);
    assert(escape_remaining == 'x');

    // A truncated replacement never damages the previously committed target and leaves no temp.
    int short_pipe[2] = {-1, -1};
    assert(pipe2(short_pipe, O_CLOEXEC) == 0);
    Fd short_input(short_pipe[0]);
    {
        Fd short_write(short_pipe[1]);
        WriteAll(short_write.get(), "x", 1);
    }
    metadata = FileMetadata(2, 3);
    assert(native_obb_restore_file(root.get(), short_input.get(), "nested/main.obb", &metadata,
                                   cancel_read.get(), error.data(), error.size()) == -ENODATA);
    assert(ReadFileAt(root.get(), "nested/main.obb") == "obb");
    struct stat ignored {};
    assert(fstatat(root.get(), "nested/.obb-restore-2.tmp", &ignored, AT_SYMLINK_NOFOLLOW) != 0);
    assert(errno == ENOENT);

    // Storage-unavailable restore consumes exactly the declared payload, preserving stream
    // alignment, and detects a truncated archive segment.
    int discard_pipe[2] = {-1, -1};
    assert(pipe2(discard_pipe, O_CLOEXEC) == 0);
    Fd discard_input(discard_pipe[0]);
    Fd discard_write(discard_pipe[1]);
    WriteAll(discard_write.get(), "abcd", 4);
    assert(native_obb_discard_restore_payload(discard_input.get(), 3, cancel_read.get(),
                                              error.data(), error.size()) == 0);
    char remaining = '\0';
    assert(read(discard_input.get(), &remaining, 1) == 1);
    assert(remaining == 'd');

    int truncated_discard_pipe[2] = {-1, -1};
    assert(pipe2(truncated_discard_pipe, O_CLOEXEC) == 0);
    Fd truncated_discard_input(truncated_discard_pipe[0]);
    {
        Fd truncated_discard_write(truncated_discard_pipe[1]);
        WriteAll(truncated_discard_write.get(), "x", 1);
    }
    assert(native_obb_discard_restore_payload(truncated_discard_input.get(), 2, cancel_read.get(),
                                              error.data(), error.size()) == -ENODATA);

    // Backup preserves the Android chunk framing and semantic tar path, then emits zero EOD.
    int backup_pipe[2] = {-1, -1};
    assert(pipe2(backup_pipe, O_CLOEXEC) == 0);
    Fd backup_read(backup_pipe[0]);
    {
        Fd backup_write(backup_pipe[1]);
        assert(native_obb_backup_tree(root.get(), backup_write.get(), "com.example.game",
                                      cancel_read.get(), error.data(), error.size()) == 0);
    }
    const std::vector<uint8_t> framed = ReadAll(backup_read.get());
    assert(framed.size() >= 4 + 512 + 4 + 512 + 4);
    uint32_t first_chunk = 0;
    memcpy(&first_chunk, framed.data(), sizeof(first_chunk));
    assert(ntohl(first_chunk) == 512);
    const char* header = reinterpret_cast<const char*>(framed.data() + 4);
    assert(std::string(header).find("apps/com.example.game/obb/nested/main.obb") == 0);
    uint32_t eod = 1;
    memcpy(&eod, framed.data() + framed.size() - sizeof(eod), sizeof(eod));
    assert(eod == 0);

    assert(unlinkat(root.get(), "nested/main.obb", 0) == 0);
    assert(unlinkat(root.get(), "escape", 0) == 0);
    assert(unlinkat(root.get(), "nested", AT_REMOVEDIR) == 0);
    assert(rmdir(root_path) == 0);
    return 0;
}
