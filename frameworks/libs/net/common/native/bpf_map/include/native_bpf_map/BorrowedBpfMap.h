// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * Stateless C++ view of the original com.android.net.module.util.BpfMap FD cache.
 * The map descriptor belongs to the one shared BpfMap image, never to this view.
 */
#pragma once

#include <android-base/result.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <functional>

extern "C" int native_bpf_map_cached_fd_get(const uint8_t* path, size_t length, int mode,
                                             int key_size, int value_size, int* output,
                                             int* failed_operation);
extern "C" int native_bpf_map_write(int fd, const void* key, const void* value, int flags);
extern "C" int native_bpf_map_delete(int fd, const void* key);
extern "C" int native_bpf_map_find(int fd, const void* key, void* value);
extern "C" int native_bpf_map_next(int fd, const void* key, void* next_key);

namespace android::bpf {

template <typename Key, typename Value>
class BorrowedBpfMap {
  public:
    BorrowedBpfMap() = default;
    BorrowedBpfMap(const BorrowedBpfMap&) = delete;
    BorrowedBpfMap& operator=(const BorrowedBpfMap&) = delete;

    android::base::Result<void> init(const char* path) {
        int fd = -1;
        int failedOperation = 0;
        const int status = native_bpf_map_cached_fd_get(
                reinterpret_cast<const uint8_t*>(path), strlen(path), 0, sizeof(Key),
                sizeof(Value), &fd, &failedOperation);
        if (status != 0) {
            errno = status;
            const char* operation = failedOperation == 1 ? "nativeBpfFdGet KeySize"
                    : failedOperation == 2 ? "nativeBpfFdGet ValueSize" : "nativeBpfFdGet";
            return ErrnoErrorf("{} for {}", operation, path);
        }
        fd_ = fd;
        return {};
    }

    bool isValid() const { return fd_ >= 0; }
    int rawFd() const { return fd_; }

    android::base::Result<Value> readValue(const Key& key) const {
        Value value{};
        const int status = native_bpf_map_find(fd_, &key, &value);
        if (status != 0) {
            errno = status;
            return ErrnoErrorf("Read value of map {} failed", fd_);
        }
        return value;
    }

    android::base::Result<void> writeValue(const Key& key, const Value& value, int flags) {
        const int status = native_bpf_map_write(fd_, &key, &value, flags);
        if (status != 0) {
            errno = status;
            return ErrnoErrorf("Write to map {} failed", fd_);
        }
        return {};
    }

    android::base::Result<void> deleteValue(const Key& key) {
        const int status = native_bpf_map_delete(fd_, &key);
        if (status != 0) {
            errno = status;
            return ErrnoErrorf("Delete entry from map {} failed", fd_);
        }
        return {};
    }

    // BpfMap.java computes the next key before callback delivery; getValue can be null if a
    // concurrent writer removed the current entry. The pointer is therefore nullable.
    android::base::Result<void> iterateWithValue(const std::function<android::base::Result<void>(
            const Key&, const Value*, const BorrowedBpfMap&)>& action) const {
        Key key{};
        int status = native_bpf_map_next(fd_, nullptr, &key);
        if (status == ENOENT) return {};
        if (status != 0) {
            errno = status;
            return ErrnoErrorf("Get first key of map {} failed", fd_);
        }
        while (true) {
            Value value{};
            const int lookupStatus = native_bpf_map_find(fd_, &key, &value);
            if (lookupStatus != 0 && lookupStatus != ENOENT) {
                errno = lookupStatus;
                return ErrnoErrorf("Read value of map {} failed", fd_);
            }
            Key next{};
            const int nextStatus = native_bpf_map_next(fd_, &key, &next);
            if (nextStatus != 0 && nextStatus != ENOENT) {
                errno = nextStatus;
                return ErrnoErrorf("Get next key of map {} failed", fd_);
            }
            auto result = action(key, lookupStatus == 0 ? &value : nullptr, *this);
            if (!result.ok()) return result;
            if (nextStatus == ENOENT) return {};
            key = next;
        }
    }

    // Java clear() repeats getFirstKey and ignores a raced ENOENT from deletion.
    android::base::Result<void> clear() {
        while (true) {
            Key key{};
            const int nextStatus = native_bpf_map_next(fd_, nullptr, &key);
            if (nextStatus == ENOENT) return {};
            if (nextStatus != 0) {
                errno = nextStatus;
                return ErrnoErrorf("Get first key of map {} failed", fd_);
            }
            const int deleteStatus = native_bpf_map_delete(fd_, &key);
            if (deleteStatus == 0 || deleteStatus == ENOENT) continue;
            errno = deleteStatus;
            return ErrnoErrorf("Delete entry from map {} failed", fd_);
        }
    }

  private:
    int fd_ = -1;
};

}  // namespace android::bpf
