// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <android-base/unique_fd.h>
#include <binder/Parcelable.h>
#include <stdint.h>
#include <utils/String16.h>

namespace com::android::server::dropbox {

// Wire-compatible with android.os.DropBoxManager.Entry. This private server type avoids changing
// the public framework C++ wrapper, whose pre-nullability class is not movable and therefore
// cannot be placed in the generated optional return.
class NativeDropBoxEntry final : public ::android::Parcelable {
public:
    NativeDropBoxEntry();
    NativeDropBoxEntry(::android::String16 tag, int64_t timestampMillis, int32_t flags);
    NativeDropBoxEntry(::android::String16 tag, int64_t timestampMillis, int32_t flags,
                       ::android::base::unique_fd fd);
    NativeDropBoxEntry(NativeDropBoxEntry&&) noexcept = default;
    NativeDropBoxEntry& operator=(NativeDropBoxEntry&&) noexcept = default;
    ~NativeDropBoxEntry() override = default;

    NativeDropBoxEntry(const NativeDropBoxEntry&) = delete;
    NativeDropBoxEntry& operator=(const NativeDropBoxEntry&) = delete;

    ::android::status_t writeToParcel(::android::Parcel* parcel) const override;
    ::android::status_t readFromParcel(const ::android::Parcel* parcel) override;

private:
    ::android::String16 mTag;
    int64_t mTimestampMillis = 0;
    int32_t mFlags = 1;
    ::android::base::unique_fd mFd;
};

} // namespace com::android::server::dropbox
