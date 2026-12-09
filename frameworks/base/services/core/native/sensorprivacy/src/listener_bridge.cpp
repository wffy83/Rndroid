// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native ISensorPrivacyListener transport, reused from the mature AOSP libsensorprivacy.
#include <android/binder_libbinder.h>
#include <android/hardware/ISensorPrivacyListener.h>
#include <binder/IInterface.h>
#include <cstdint>

extern "C" void native_sensor_privacy_notify(AIBinder* target, int32_t toggleType,
        int32_t sensor, bool enabled, void* context,
        void (*error)(void*, int32_t, int32_t, int32_t, const char*)) {
    auto listener = android::interface_cast<android::hardware::ISensorPrivacyListener>(
            AIBinder_toPlatformBinder(target));
    const auto status = listener->onSensorPrivacyChanged(toggleType, sensor, enabled);
    if (!status.isOk()) {
        error(context, status.exceptionCode(), status.transactionError(),
                status.serviceSpecificErrorCode(), status.exceptionMessage().string());
    }
}
