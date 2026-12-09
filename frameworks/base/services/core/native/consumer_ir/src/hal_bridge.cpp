// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// ConsumerIrService's original AIDL-first/HIDL-fallback HAL access without JNI.

#include <aidl/android/hardware/ir/IConsumerIr.h>
#include <android/binder_manager.h>
#include <android/binder_status.h>
#include <android/hardware/ir/1.0/IConsumerIr.h>
#include <log/log.h>

#include <cstdlib>
#include <memory>
#include <vector>

using AidlIr = aidl::android::hardware::ir::IConsumerIr;
using AidlRange = aidl::android::hardware::ir::ConsumerIrFreqRange;
using HidlIr = android::hardware::ir::V1_0::IConsumerIr;
using HidlRange = android::hardware::ir::V1_0::ConsumerIrFreqRange;

namespace {
struct Hal {
    std::shared_ptr<AidlIr> aidl;
    android::sp<HidlIr> hidl;
};
struct Result {
    int32_t exception;
    int32_t service_error;
};
Result status(const ndk::ScopedAStatus& value) {
    return {value.getExceptionCode(), value.getServiceSpecificError()};
}
} // namespace

extern "C" void* native_consumer_ir_hal_open() {
    // ServiceManager.waitForDeclaredService(IConsumerIr.DESCRIPTOR + "/default").
    constexpr char kName[] = "android.hardware.ir.IConsumerIr/default";
    ndk::SpAIBinder binder(AServiceManager_isDeclared(kName)
        ? AServiceManager_waitForService(kName) : nullptr);
    if (binder.get() != nullptr) {
        auto aidl = AidlIr::fromBinder(binder);
        if (aidl != nullptr) return new Hal{std::move(aidl), nullptr};
    }
    // Original JNI getHidlHalService fallback. This does not introduce a new HAL owner.
    auto hidl = HidlIr::getService();
    if (hidl != nullptr) return new Hal{nullptr, std::move(hidl)};
    return nullptr;
}

extern "C" void native_consumer_ir_hal_close(void* raw) {
    delete static_cast<Hal*>(raw);
}

extern "C" Result native_consumer_ir_hal_transmit(void* raw, int32_t frequency,
                                                     const int32_t* pattern, size_t length) {
    auto& hal = *static_cast<Hal*>(raw);
    if (hal.aidl != nullptr) {
        std::vector<int32_t> slices;
        if (length != 0) slices.assign(pattern, pattern + length);
        return status(hal.aidl->transmit(frequency, slices));
    }
    android::hardware::hidl_vec<int32_t> slices;
    slices.setToExternal(const_cast<int32_t*>(pattern), length);
    auto returned = hal.hidl->transmit(frequency, slices);
    if (!returned.isOk() || !static_cast<bool>(returned)) {
        ALOGE("ConsumerIrService HIDL Error transmitting: -1");
    }
    return {0, 0}; // Original Java logs HIDL's negative result; it does not throw.
}

extern "C" Result native_consumer_ir_hal_frequencies(void* raw, int32_t** output,
                                                        size_t* length, bool* is_null) {
    *output = nullptr;
    *length = 0;
    *is_null = false;
    auto& hal = *static_cast<Hal*>(raw);
    if (hal.aidl != nullptr) {
        std::vector<AidlRange> ranges;
        auto call = hal.aidl->getCarrierFreqs(&ranges);
        if (!call.isOk()) return status(call);
        if (ranges.empty()) ALOGE("ConsumerIrService Error getting carrier frequencies.");
        *length = ranges.size() * 2;
        if (*length == 0) return {0, 0};
        *output = static_cast<int32_t*>(std::malloc(*length * sizeof(int32_t)));
        if (*output == nullptr) return {EX_ILLEGAL_STATE, 0};
        for (size_t i = 0; i < ranges.size(); ++i) {
            (*output)[2 * i] = ranges[i].minHz;
            (*output)[2 * i + 1] = ranges[i].maxHz;
        }
        return {0, 0};
    }
    bool success = false;
    android::hardware::hidl_vec<HidlRange> ranges;
    auto call = hal.hidl->getCarrierFreqs([&](bool ok,
             const android::hardware::hidl_vec<HidlRange>& value) {
        success = ok;
        ranges = value;
    });
    if (!call.isOk() || !success) {
        *is_null = true; // Original JNI returns null when the HIDL HAL reports failure.
        return {0, 0};
    }
    *length = ranges.size() * 2;
    if (*length == 0) return {0, 0};
    *output = static_cast<int32_t*>(std::malloc(*length * sizeof(int32_t)));
    if (*output == nullptr) return {EX_ILLEGAL_STATE, 0};
    for (size_t i = 0; i < ranges.size(); ++i) {
        (*output)[2 * i] = ranges[i].min;
        (*output)[2 * i + 1] = ranges[i].max;
    }
    return {0, 0};
}

extern "C" void native_consumer_ir_hal_free(void* output) {
    std::free(output);
}
