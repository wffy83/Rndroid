// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// IPowerManager's WorkSource parcelable bridge. Reuse the mature original native serializer;
// this bridge owns no attribution state and does not implement WorkChain serialization.
#include <android/WorkSource.h>
#include <android/binder_libbinder.h>
#include <binder/Parcel.h>
#include <utils/Errors.h>
#include <cstdint>
#include <optional>
#include <utility>
#include <vector>

struct NativePowerWorkSourceName { const uint16_t* data; size_t length; };

extern "C" int32_t native_power_work_source_write(AParcel* parcel, const int32_t* uids,
        size_t count, const NativePowerWorkSourceName* names) {
    std::vector<int32_t> uidValues(uids, uids + count);
    std::optional<std::vector<std::optional<android::String16>>> nameValues;
    if (names != nullptr) {
        nameValues.emplace();
        nameValues->reserve(count);
        for (size_t i = 0; i < count; ++i) {
            if (names[i].data == nullptr) nameValues->emplace_back(std::nullopt);
            else nameValues->emplace_back(android::String16(
                    reinterpret_cast<const char16_t*>(names[i].data), names[i].length));
        }
    }
    return android::os::WorkSource(std::move(uidValues), std::move(nameValues))
            .writeToParcel(AParcel_viewPlatformParcel(parcel));
}
