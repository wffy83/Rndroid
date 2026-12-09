// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <binder/Parcel.h>
#include <errno.h>
#include <native_dropbox/native_dropbox_entry.h>
#include <unistd.h>

#include <optional>
#include <utility>
#include <vector>

namespace com::android::server::dropbox {

constexpr int32_t kHasByteArray = 8;

NativeDropBoxEntry::NativeDropBoxEntry() = default;

NativeDropBoxEntry::NativeDropBoxEntry(::android::String16 tag, int64_t timestampMillis,
                                       int32_t flags)
      : mTag(std::move(tag)), mTimestampMillis(timestampMillis), mFlags(flags) {}

NativeDropBoxEntry::NativeDropBoxEntry(::android::String16 tag, int64_t timestampMillis,
                                       int32_t flags, ::android::base::unique_fd fd)
      : mTag(std::move(tag)),
        mTimestampMillis(timestampMillis),
        mFlags(flags),
        mFd(std::move(fd)) {}

::android::status_t NativeDropBoxEntry::writeToParcel(::android::Parcel* parcel) const {
    ::android::status_t result = parcel->writeString16(mTag);
    if (result != ::android::OK) return result;
    result = parcel->writeInt64(mTimestampMillis);
    if (result != ::android::OK) return result;
    if (mFd.ok()) {
        result = parcel->writeInt32(mFlags & ~kHasByteArray);
        if (result != ::android::OK) return result;
        return parcel->writeParcelFileDescriptor(mFd);
    }
    result = parcel->writeInt32(mFlags | kHasByteArray);
    if (result != ::android::OK) return result;
    return parcel->writeByteVector(std::optional<std::vector<uint8_t>>());
}

::android::status_t NativeDropBoxEntry::readFromParcel(const ::android::Parcel* parcel) {
    ::android::status_t result = parcel->readString16(&mTag);
    if (result != ::android::OK) return result;
    result = parcel->readInt64(&mTimestampMillis);
    if (result != ::android::OK) return result;
    result = parcel->readInt32(&mFlags);
    if (result != ::android::OK) return result;
    if ((mFlags & kHasByteArray) != 0) {
        std::optional<std::vector<uint8_t>> bytes;
        result = parcel->readByteVector(&bytes);
        mFlags &= ~kHasByteArray;
        return result;
    }
    const int fd = parcel->readParcelFileDescriptor();
    if (fd < 0) return ::android::BAD_VALUE;
    mFd.reset(dup(fd));
    return mFd.ok() ? ::android::OK : -errno;
}

} // namespace com::android::server::dropbox
