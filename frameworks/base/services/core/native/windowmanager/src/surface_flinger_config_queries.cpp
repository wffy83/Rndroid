// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original WMS queryWideColorGamutSupport/queryHdrSupport. Only the existing
// C++ sysprop and ConfigStore language boundary lives here; no state/cache.
#include <SurfaceFlingerProperties.sysprop.h>
#include <android/hardware/configstore/1.0/ISurfaceFlingerConfigs.h>

using android::hardware::configstore::V1_0::ISurfaceFlingerConfigs;
using android::hardware::configstore::V1_0::OptionalBool;

// ABI-INTEROP: hasWideColorDisplay
extern "C" bool native_wm_query_wide_color_gamut_support() {
    const auto property = android::sysprop::SurfaceFlingerProperties::has_wide_color_display();
    if (property.has_value()) return property.value();
    // Original legacy HwBinder.getService(..., retry=false), not getService's
    // blocking retry variant. Absence is its caught NoSuchElementException.
    const auto service = ISurfaceFlingerConfigs::tryGetService();
    if (service == nullptr) return false;
    bool value = false;
    const auto result = service->hasWideColorDisplay([&value](const OptionalBool& reply) {
        value = reply.value; // Java reads value, not specified.
    });
    // The generated HIDL Java proxy turns transport failure into the caught
    // RemoteException. A value set before failure is not returned.
    return result.isOk() ? value : false;
}

// ABI-INTEROP: hasHDRDisplay
extern "C" bool native_wm_query_hdr_support() {
    const auto property = android::sysprop::SurfaceFlingerProperties::has_HDR_display();
    if (property.has_value()) return property.value();
    const auto service = ISurfaceFlingerConfigs::tryGetService();
    if (service == nullptr) return false;
    bool value = false;
    const auto result = service->hasHDRDisplay([&value](const OptionalBool& reply) {
        value = reply.value;
    });
    return result.isOk() ? value : false;
}
