// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <androidfw/BackupHelpers.h>
#include <utils/String8.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <vector>

namespace {

constexpr size_t kMaxEntityBytes = 64 * 1024 * 1024;
constexpr size_t kMaxStreamBytes = 128 * 1024 * 1024;

using ReadCallback = bool (*)(void* context, const uint8_t* key, size_t key_size,
                              const uint8_t* data, size_t data_size, bool deleted);

struct ByteSlice {
    const uint8_t* data;
    size_t size;
};

struct EntitySlice {
    ByteSlice key;
    ByteSlice data;
    bool deleted;
};

} // namespace

extern "C" int32_t native_local_transport_read_entities(int fd, ReadCallback callback,
                                                        void* context) {
    if (fd < 0 || callback == nullptr) {
        return EINVAL;
    }
    android::BackupDataReader reader(fd);
    size_t stream_bytes = 0;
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
        const bool deleted = data_size == std::numeric_limits<size_t>::max();
        if (!deleted &&
            (data_size > kMaxEntityBytes || stream_bytes > kMaxStreamBytes - data_size)) {
            return EFBIG;
        }
        std::vector<uint8_t> data(deleted ? 0 : data_size);
        size_t offset = 0;
        while (offset < data.size()) {
            const ssize_t count = reader.ReadEntityData(data.data() + offset, data.size() - offset);
            if (count <= 0) {
                return count < 0 ? EIO : ENODATA;
            }
            offset += static_cast<size_t>(count);
        }
        stream_bytes += data.size();
        if (!callback(context, reinterpret_cast<const uint8_t*>(key.string()), key.size(),
                      data.data(), data.size(), deleted)) {
            return ECANCELED;
        }
    }
}

extern "C" int32_t native_local_transport_write_entities(int fd, const EntitySlice* entities,
                                                         size_t entity_count) {
    if (fd < 0 || (entities == nullptr && entity_count != 0)) {
        return EINVAL;
    }
    android::BackupDataWriter writer(fd);
    for (size_t index = 0; index < entity_count; ++index) {
        const EntitySlice& entity = entities[index];
        if (entity.key.data == nullptr || entity.key.size == 0 ||
            (entity.data.data == nullptr && entity.data.size != 0) ||
            entity.key.size > static_cast<size_t>(std::numeric_limits<int32_t>::max()) ||
            entity.data.size > kMaxEntityBytes) {
            return EINVAL;
        }
        const android::String8 key(reinterpret_cast<const char*>(entity.key.data), entity.key.size);
        const size_t data_size =
                entity.deleted ? std::numeric_limits<size_t>::max() : entity.data.size;
        android::status_t status = writer.WriteEntityHeader(key, data_size);
        if (status != android::NO_ERROR) {
            return status;
        }
        if (!entity.deleted && entity.data.size != 0) {
            status = writer.WriteEntityData(entity.data.data, entity.data.size);
            if (status != android::NO_ERROR) {
                return status;
            }
        }
    }
    return android::NO_ERROR;
}
