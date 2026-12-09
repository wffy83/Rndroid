// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <androidfw/BackupHelpers.h>
#include <fcntl.h>
#include <openssl/sha.h>
#include <unistd.h>
#include <utils/String8.h>

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <new>
#include <vector>

namespace {

constexpr size_t kMaxEntityBytes = 64 * 1024 * 1024;

using EntityCallback = bool (*)(void* context, const uint8_t* key, size_t key_size,
                                const uint8_t* data, size_t data_size);
using ProtectedKeyCallback = int32_t (*)(void* context, const uint8_t* key, uint32_t key_size);

struct ByteSlice {
    const uint8_t* data;
    size_t size;
};

bool Matches(const android::String8& key, const ByteSlice& candidate) {
    return key.size() == candidate.size &&
            memcmp(key.string(), candidate.data, candidate.size) == 0;
}

int DuplicateCloseOnExec(int fd) {
    int duplicate;
    do {
        duplicate = fcntl(fd, F_DUPFD_CLOEXEC, 0);
    } while (duplicate < 0 && errno == EINTR);
    return duplicate;
}

int32_t CloseWithStatus(int fd) {
    if (fd < 0 || close(fd) == 0) {
        return 0;
    }
    return errno == 0 ? EIO : errno;
}

size_t PaddingFor(uint64_t position) {
    return static_cast<size_t>((4 - (position % 4)) % 4);
}

int32_t CurrentOffset(int fd, off_t* offset) {
    const off_t current = lseek(fd, 0, SEEK_CUR);
    if (current < 0) {
        return errno == 0 ? EIO : errno;
    }
    *offset = current;
    return 0;
}

// Validate JNI modified UTF-8 and return the first Java UTF-16 code unit. Modified UTF-8 encodes
// supplementary characters as two three-byte surrogate units and permits lone surrogates.
bool FirstModifiedUtf16Unit(const uint8_t* bytes, size_t size, uint16_t* first_unit) {
    if (bytes == nullptr || size == 0 || first_unit == nullptr) {
        return false;
    }

    bool have_first = false;
    size_t offset = 0;
    while (offset < size) {
        const uint8_t first = bytes[offset];
        uint32_t value;
        size_t width;
        if (first != 0 && first < 0x80) {
            value = first;
            width = 1;
        } else if ((first & 0xe0) == 0xc0) {
            if (offset + 1 >= size || (bytes[offset + 1] & 0xc0) != 0x80) {
                return false;
            }
            value = (static_cast<uint32_t>(first & 0x1f) << 6) |
                    static_cast<uint32_t>(bytes[offset + 1] & 0x3f);
            // Modified UTF-8's C0 80 encoding of NUL is the only permitted overlong sequence.
            if (value < 0x80 && value != 0) {
                return false;
            }
            width = 2;
        } else if ((first & 0xf0) == 0xe0) {
            if (offset + 2 >= size || (bytes[offset + 1] & 0xc0) != 0x80 ||
                (bytes[offset + 2] & 0xc0) != 0x80) {
                return false;
            }
            value = (static_cast<uint32_t>(first & 0x0f) << 12) |
                    (static_cast<uint32_t>(bytes[offset + 1] & 0x3f) << 6) |
                    static_cast<uint32_t>(bytes[offset + 2] & 0x3f);
            if (value < 0x800) {
                return false;
            }
            // Surrogate values, including lone surrogates, are intentional in modified UTF-8.
            width = 3;
        } else {
            return false;
        }

        if (!have_first) {
            *first_unit = static_cast<uint16_t>(value);
            have_first = true;
        }
        offset += width;
    }
    return have_first;
}

class NativeBackupDataWriter {
public:
    explicit NativeBackupDataWriter(int fd) : mFd(fd), mWriter(fd) {}

    ~NativeBackupDataWriter() {
        if (mFd >= 0) {
            close(mFd);
        }
    }

    int32_t WriteHeader(const uint8_t* key_bytes, uint32_t key_size, int32_t data_size) {
        if (mStatus != 0) {
            return mStatus;
        }
        if (key_bytes == nullptr || key_size == 0 ||
            key_size > static_cast<uint32_t>(std::numeric_limits<int32_t>::max()) ||
            data_size < -1) {
            return Poison(EINVAL);
        }
        uint16_t ignored_first_unit;
        if (!FirstModifiedUtf16Unit(key_bytes, key_size, &ignored_first_unit)) {
            return Poison(EILSEQ);
        }

        android::String8 key(reinterpret_cast<const char*>(key_bytes), key_size);
        if (key.size() != key_size) {
            return Poison(ENOMEM);
        }
        off_t before;
        int32_t status = CurrentOffset(mFd, &before);
        if (status != 0) {
            return Poison(status);
        }
        // BackupDataWriter records errno after a positive short write even though POSIX leaves it
        // unchanged. Seed a fail-closed value, then independently verify the offset delta below.
        errno = EIO;
        const size_t androidfw_size = data_size == -1 ? static_cast<size_t>(-1)
                                                      : static_cast<size_t>(data_size);
        status = mWriter.WriteEntityHeader(key, androidfw_size);
        if (status != android::NO_ERROR) {
            return Poison(status);
        }
        off_t after;
        status = CurrentOffset(mFd, &after);
        const uint64_t expected = PaddingFor(static_cast<uint64_t>(before)) +
                sizeof(android::entity_header_v1) + key_size + 1 + PaddingFor(key_size + 1);
        if (status != 0 || after < before || static_cast<uint64_t>(after - before) != expected) {
            return Poison(status == 0 ? EIO : status);
        }
        return 0;
    }

    int32_t WriteData(const uint8_t* data, uint32_t data_size) {
        if (mStatus != 0) {
            return mStatus;
        }
        if (data == nullptr && data_size != 0) {
            return Poison(EINVAL);
        }
        off_t before;
        int32_t status = CurrentOffset(mFd, &before);
        if (status != 0) {
            return Poison(status);
        }
        errno = EIO;
        status = mWriter.WriteEntityData(data, data_size);
        if (status != android::NO_ERROR) {
            return Poison(status);
        }
        off_t after;
        status = CurrentOffset(mFd, &after);
        if (status != 0 || after < before || static_cast<uint64_t>(after - before) != data_size) {
            return Poison(status == 0 ? EIO : status);
        }
        return 0;
    }

    int32_t Finish() {
        if (mStatus != 0) {
            return mStatus;
        }
        const int fd = mFd;
        mFd = -1;
        mStatus = CloseWithStatus(fd);
        return mStatus;
    }

private:
    int32_t Poison(int32_t status) {
        mStatus = status == 0 ? EIO : status;
        return mStatus;
    }

    int mFd;
    android::BackupDataWriter mWriter;
    int32_t mStatus = 0;
};

int32_t ValidateBackupData(int fd, ProtectedKeyCallback callback, void* context) {
    const int duplicate = DuplicateCloseOnExec(fd);
    if (duplicate < 0) {
        return errno == 0 ? EIO : errno;
    }
    off_t saved_offset = 0;
    int32_t result = CurrentOffset(duplicate, &saved_offset);
    const bool have_saved_offset = result == 0;
    if (result == 0 && lseek(duplicate, 0, SEEK_SET) < 0) {
        result = errno == 0 ? EIO : errno;
    }

    if (result == 0) {
        android::BackupDataReader reader(duplicate);
        while (result == 0) {
            off_t before_header;
            result = CurrentOffset(duplicate, &before_header);
            if (result != 0) {
                break;
            }
            bool done = false;
            int type = 0;
            // BackupDataReader has the same stale-errno behavior for positive short reads.
            errno = EIO;
            result = reader.ReadNextHeader(&done, &type);
            off_t after_header;
            const int32_t offset_status = CurrentOffset(duplicate, &after_header);
            if (result == 0 && offset_status != 0) {
                result = offset_status;
            }
            if (result != 0) {
                break;
            }
            if (done) {
                const uint64_t advanced = after_header < before_header
                        ? std::numeric_limits<uint64_t>::max()
                        : static_cast<uint64_t>(after_header - before_header);
                const size_t padding = PaddingFor(static_cast<uint64_t>(before_header));
                if (advanced != 0 && advanced != padding) {
                    result = EIO;
                }
                break;
            }
            if (type != android::BACKUP_HEADER_ENTITY_V1) {
                result = EINVAL;
                break;
            }

            android::String8 key;
            size_t data_size = 0;
            result = reader.ReadEntityHeader(&key, &data_size);
            if (result != 0) {
                break;
            }
            const uint64_t expected_header = PaddingFor(static_cast<uint64_t>(before_header)) +
                    sizeof(android::entity_header_v1) + key.size() + 1 +
                    PaddingFor(key.size() + 1);
            if (after_header < before_header ||
                static_cast<uint64_t>(after_header - before_header) != expected_header) {
                result = EIO;
                break;
            }

            uint16_t first_unit;
            const auto* key_bytes = reinterpret_cast<const uint8_t*>(key.string());
            if (key.size() > std::numeric_limits<uint32_t>::max() ||
                !FirstModifiedUtf16Unit(key_bytes, key.size(), &first_unit)) {
                result = EILSEQ;
                break;
            }
            if (first_unit >= 0xff00) {
                if (callback(context, key_bytes, static_cast<uint32_t>(key.size())) != 1) {
                    result = ECANCELED;
                }
                break;
            }

            const bool deleted = data_size == static_cast<size_t>(-1);
            if (!deleted && data_size > static_cast<size_t>(std::numeric_limits<int32_t>::max())) {
                result = EINVAL;
                break;
            }
            std::array<uint8_t, 32 * 1024> buffer;
            size_t remaining = deleted ? 0 : data_size;
            while (remaining > 0) {
                const size_t requested = std::min(remaining, buffer.size());
                const ssize_t amount = reader.ReadEntityData(buffer.data(), requested);
                if (amount <= 0) {
                    result = reader.Status();
                    if (result == 0) {
                        result = EIO;
                    }
                    break;
                }
                remaining -= static_cast<size_t>(amount);
            }
            if (result == 0) {
                off_t after_data;
                result = CurrentOffset(duplicate, &after_data);
                if (result == 0 &&
                    (after_data < after_header ||
                     static_cast<uint64_t>(after_data - after_header) !=
                             (deleted ? 0 : data_size))) {
                    result = EIO;
                }
            }
        }
    }

    if (have_saved_offset && lseek(duplicate, saved_offset, SEEK_SET) < 0) {
        result = errno == 0 ? EIO : errno;
    }
    const int32_t close_status = CloseWithStatus(duplicate);
    return close_status != 0 ? close_status : result;
}

} // namespace

static_assert(sizeof(int) == sizeof(int32_t));

extern "C" int32_t native_backup_data_writer_create(int32_t fd, void** writer_out) {
    if (fd < 0 || writer_out == nullptr) {
        return EINVAL;
    }
    *writer_out = nullptr;
    const int duplicate = DuplicateCloseOnExec(fd);
    if (duplicate < 0) {
        return errno == 0 ? EIO : errno;
    }
    off_t ignored_offset;
    const int32_t offset_status = CurrentOffset(duplicate, &ignored_offset);
    if (offset_status != 0) {
        close(duplicate);
        return offset_status;
    }
    auto* writer = new (std::nothrow) NativeBackupDataWriter(duplicate);
    if (writer == nullptr) {
        close(duplicate);
        return ENOMEM;
    }
    *writer_out = writer;
    return 0;
}

extern "C" int32_t native_backup_data_writer_write_header(void* writer, const uint8_t* key,
                                                           uint32_t key_size, int32_t data_size) {
    if (writer == nullptr) {
        return EINVAL;
    }
    return static_cast<NativeBackupDataWriter*>(writer)->WriteHeader(key, key_size, data_size);
}

extern "C" int32_t native_backup_data_writer_write_data(void* writer, const uint8_t* data,
                                                         uint32_t data_size) {
    if (writer == nullptr) {
        return EINVAL;
    }
    return static_cast<NativeBackupDataWriter*>(writer)->WriteData(data, data_size);
}

extern "C" int32_t native_backup_data_writer_finish(void* writer) {
    if (writer == nullptr) {
        return EINVAL;
    }
    return static_cast<NativeBackupDataWriter*>(writer)->Finish();
}

extern "C" void native_backup_data_writer_destroy(void* writer) {
    delete static_cast<NativeBackupDataWriter*>(writer);
}

extern "C" int32_t native_backup_validate_key_value_stage(int32_t fd,
                                                           int32_t reject_protected_keys,
                                                           ProtectedKeyCallback callback,
                                                           void* context) {
    if (fd < 0 || (reject_protected_keys != 0 && reject_protected_keys != 1) ||
        callback == nullptr) {
        return EINVAL;
    }
    // API 34 does not open or inspect system/pseudo-package streams in checkBackupData().
    if (reject_protected_keys == 0) {
        return 0;
    }
    return ValidateBackupData(fd, callback, context);
}

extern "C" int32_t native_backup_read_entities(int fd, EntityCallback callback, void* context) {
    if (fd < 0 || callback == nullptr) {
        return EINVAL;
    }
    if (lseek(fd, 0, SEEK_SET) < 0) {
        return errno;
    }

    android::BackupDataReader reader(fd);
    while (true) {
        bool done = false;
        int type = 0;
        android::status_t status = reader.ReadNextHeader(&done, &type);
        if (status != android::NO_ERROR) {
            return status;
        }
        if (done) {
            return android::NO_ERROR;
        }
        if (type != android::BACKUP_HEADER_ENTITY_V1) {
            return EINVAL;
        }

        android::String8 key;
        size_t data_size = 0;
        status = reader.ReadEntityHeader(&key, &data_size);
        if (status != android::NO_ERROR) {
            return status;
        }
        // PM metadata never contains deletion entities. This also rejects a signed -1 dataSize
        // after BackupDataReader's legacy size_t conversion.
        if (data_size > kMaxEntityBytes) {
            return EFBIG;
        }
        std::vector<uint8_t> data(data_size);
        size_t offset = 0;
        while (offset < data.size()) {
            ssize_t read = reader.ReadEntityData(data.data() + offset, data.size() - offset);
            if (read <= 0) {
                return read < 0 ? EIO : ENODATA;
            }
            offset += static_cast<size_t>(read);
        }
        if (!callback(context, reinterpret_cast<const uint8_t*>(key.string()), key.size(),
                      data.data(), data.size())) {
            return ECANCELED;
        }
    }
}

extern "C" int32_t native_backup_filter_restore_entities(int input_fd, int output_fd,
                                                         const ByteSlice* excluded_keys,
                                                         size_t excluded_key_count,
                                                         EntityCallback widget_callback,
                                                         void* widget_context) {
    if (input_fd < 0 || output_fd < 0 || (excluded_keys == nullptr && excluded_key_count != 0) ||
        widget_callback == nullptr) {
        return EINVAL;
    }
    if (lseek(input_fd, 0, SEEK_SET) < 0 || ftruncate(output_fd, 0) < 0 ||
        lseek(output_fd, 0, SEEK_SET) < 0) {
        return errno;
    }

    constexpr char kWidgetStateKey[] = "\xef\xbf\xad\xef\xbf\xadwidget";
    android::BackupDataReader reader(input_fd);
    android::BackupDataWriter writer(output_fd);
    while (true) {
        bool done = false;
        int type = 0;
        android::status_t status = reader.ReadNextHeader(&done, &type);
        if (status != android::NO_ERROR) {
            return status;
        }
        if (done) {
            return android::NO_ERROR;
        }
        if (type != android::BACKUP_HEADER_ENTITY_V1) {
            return EINVAL;
        }

        android::String8 key;
        size_t data_size = 0;
        status = reader.ReadEntityHeader(&key, &data_size);
        if (status != android::NO_ERROR) {
            return status;
        }
        bool excluded = false;
        for (size_t i = 0; i < excluded_key_count; ++i) {
            if ((excluded_keys[i].data == nullptr && excluded_keys[i].size != 0) ||
                Matches(key, excluded_keys[i])) {
                excluded = true;
                break;
            }
        }

        const bool deleted = data_size == static_cast<size_t>(-1);
        if (!deleted && data_size > kMaxEntityBytes) {
            return EFBIG;
        }
        std::vector<uint8_t> data(deleted ? 0 : data_size);
        size_t offset = 0;
        while (offset < data.size()) {
            ssize_t read = reader.ReadEntityData(data.data() + offset, data.size() - offset);
            if (read <= 0) {
                return read < 0 ? EIO : ENODATA;
            }
            offset += static_cast<size_t>(read);
        }
        if (excluded) {
            continue;
        }
        if (key == kWidgetStateKey) {
            if (!deleted &&
                !widget_callback(widget_context, reinterpret_cast<const uint8_t*>(key.string()),
                                 key.size(), data.data(), data.size())) {
                return ECANCELED;
            }
            continue;
        }

        status = writer.WriteEntityHeader(key, data_size);
        if (status == android::NO_ERROR && !deleted && !data.empty()) {
            status = writer.WriteEntityData(data.data(), data.size());
        }
        if (status != android::NO_ERROR) {
            return status;
        }
    }
}

extern "C" int32_t native_backup_sha256(const uint8_t* data, size_t data_size,
                                        uint8_t output[SHA256_DIGEST_LENGTH]) {
    if ((data == nullptr && data_size != 0) || output == nullptr) {
        return EINVAL;
    }
    return SHA256(data, data_size, output) == nullptr ? EIO : 0;
}
