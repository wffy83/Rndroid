// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Original DisplayControl physical enumeration/token operations, without a Java Binder wrapper.
#include <android/binder_libbinder.h>
#include <android/gui/IHdrConversionConstants.h>
#include <gui/SurfaceComposerClient.h>
#include <set>

extern "C" void native_display_control_physical_ids(void* context,
        void (*accept)(void*, const int64_t*, size_t)) {
    const auto ids = android::SurfaceComposerClient::getPhysicalDisplayIds();
    std::vector<int64_t> values;
    values.reserve(ids.size());
    for (auto id : ids) values.push_back(static_cast<int64_t>(id.value));
    accept(context, values.data(), values.size());
}

extern "C" AIBinder* native_display_control_physical_token(int64_t physicalId) {
    const auto id = android::DisplayId::fromValue<android::PhysicalDisplayId>(physicalId);
    if (!id) return nullptr;
    return AIBinder_fromPlatformBinder(android::SurfaceComposerClient::getPhysicalDisplayToken(*id));
}

// Original DisplayControl JNI operations, now called directly by its Rust owner.
// These are language seams into the same SurfaceComposerClient, not owner bridges.
// ABI-INTEROP: nativeGetHdrOutputConversionSupport
extern "C" bool native_display_control_hdr_conversion_support() {
    bool supported;
    const android::status_t result =
            android::SurfaceComposerClient::getHdrOutputConversionSupport(&supported);
    return result == android::OK ? supported : false;
}

// ABI-INTEROP: nativeGetSupportedHdrOutputTypes, nativeGetHdrOutputTypesWithLatency
extern "C" void native_display_control_hdr_output_types(bool withLatency, void* context,
        void (*accept)(void*, const int32_t*, size_t)) {
    std::vector<android::gui::HdrConversionCapability> capabilities;
    android::SurfaceComposerClient::getHdrConversionCapabilities(&capabilities);
    std::set<int32_t> ordered;
    for (const auto& capability : capabilities) {
        if (capability.outputType > 0 && (!withLatency || capability.addsLatency)) {
            ordered.insert(capability.outputType);
        }
    }
    const std::vector<int32_t> values(ordered.begin(), ordered.end());
    accept(context, values.data(), values.size());
}

// ABI-INTEROP: nativeSetHdrConversionMode
extern "C" int32_t native_display_control_set_hdr_conversion(int32_t mode,
        int32_t preferredType, const int32_t* automaticTypes, size_t automaticCount) {
    android::gui::HdrConversionStrategy strategy;
    switch (mode) {
        case android::gui::IHdrConversionConstants::HdrConversionModePassthrough:
            strategy.set<android::gui::HdrConversionStrategy::Tag::passthrough>(true);
            break;
        case android::gui::IHdrConversionConstants::HdrConversionModeAuto: {
            std::vector<int32_t> types;
            if (automaticCount != 0) {
                types.assign(automaticTypes, automaticTypes + automaticCount);
            }
            strategy.set<android::gui::HdrConversionStrategy::Tag::autoAllowedHdrTypes>(types);
            break;
        }
        case android::gui::IHdrConversionConstants::HdrConversionModeForce:
            strategy.set<android::gui::HdrConversionStrategy::Tag::forceHdrConversion>(preferredType);
            break;
    }
    android::ui::Hdr preferred;
    android::SurfaceComposerClient::setHdrConversionStrategy(strategy, &preferred);
    return static_cast<int32_t>(preferred) == 0 ? -1 : static_cast<int32_t>(preferred);
}
