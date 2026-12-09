// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// OverlayProperties' original Native operations, without JNI or a second capability model.
#include <algorithm>
#include <android/binder_libbinder.h>
#include <android/gui/OverlayProperties.h>
#include <binder/Parcel.h>
#include <system/graphics.h>

using android::gui::OverlayProperties;

extern "C" void native_overlay_properties_release(void* value) {
    delete static_cast<OverlayProperties*>(value);
}

extern "C" bool native_overlay_properties_support_fp16(const void* value) {
    const auto* properties = static_cast<const OverlayProperties*>(value);
    if (properties == nullptr) return false;
    for (const auto& combination : properties->combinations) {
        if (std::find(combination.pixelFormats.begin(), combination.pixelFormats.end(),
                      static_cast<int32_t>(HAL_PIXEL_FORMAT_RGBA_FP16)) !=
                    combination.pixelFormats.end() &&
            std::find(combination.standards.begin(), combination.standards.end(),
                      static_cast<int32_t>(HAL_DATASPACE_STANDARD_BT2020)) !=
                    combination.standards.end() &&
            std::find(combination.transfers.begin(), combination.transfers.end(),
                      static_cast<int32_t>(HAL_DATASPACE_TRANSFER_ST2084)) !=
                    combination.transfers.end() &&
            std::find(combination.ranges.begin(), combination.ranges.end(),
                      static_cast<int32_t>(HAL_DATASPACE_RANGE_FULL)) !=
                    combination.ranges.end()) {
            return true;
        }
    }
    return false;
}

extern "C" bool native_overlay_properties_support_mixed(const void* value) {
    const auto* properties = static_cast<const OverlayProperties*>(value);
    return properties != nullptr && properties->supportMixedColorSpaces;
}

extern "C" void* native_overlay_properties_read(const AParcel* input, bool* present) {
    const android::Parcel* parcel = AParcel_viewPlatformParcel(input);
    // Parcel.readInt() uses the value-returning readInt32, including zero on short input.
    *present = parcel->readInt32() != 0;
    if (!*present) return nullptr;
    auto* properties = new OverlayProperties;
    if (properties->readFromParcel(parcel) != android::NO_ERROR) {
        delete properties;
        // The original CREATOR still constructs OverlayProperties(0) after this failure.
        return nullptr;
    }
    return properties;
}

extern "C" int32_t native_overlay_properties_write(const void* value, AParcel* output) {
    android::Parcel* parcel = AParcel_viewPlatformParcel(output);
    const auto* properties = static_cast<const OverlayProperties*>(value);
    // Java Parcel.writeInt reports an error; the subsequent original JNI payload writer
    // calls writeToParcel without inspecting its return status. Preserve that distinction.
    const android::status_t status = parcel->writeInt32(properties != nullptr ? 1 : 0);
    if (status != android::NO_ERROR) return status;
    if (properties != nullptr) properties->writeToParcel(parcel);
    return android::NO_ERROR;
}
