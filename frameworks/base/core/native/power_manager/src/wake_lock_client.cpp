// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_power_manager/wake_lock_client.h"

#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IBinder.h>
#include <binder/Parcel.h>
#include <utils/Errors.h>
#include <utils/String16.h>
#include <new>
#include <utility>

struct NativePowerManager {
    NativePowerManager(android::sp<android::IBinder> powerBinder,
                       android::sp<android::IBinder> thermalBinder)
          : power(std::move(powerBinder)), thermal(std::move(thermalBinder)) {}
    android::sp<android::IBinder> power;
    android::sp<android::IBinder> thermal;
};

extern "C" int32_t native_power_manager_create(AIBinder* powerBinder, AIBinder* thermalBinder,
                                               NativePowerManager** manager) {
    if (manager == nullptr || powerBinder == nullptr || thermalBinder == nullptr) {
        return android::BAD_VALUE;
    }
    *manager = nullptr;
    auto power = AIBinder_toPlatformBinder(powerBinder);
    auto thermal = AIBinder_toPlatformBinder(thermalBinder);
    if (power == nullptr || thermal == nullptr) return android::BAD_TYPE;
    auto* result = new (std::nothrow) NativePowerManager(std::move(power), std::move(thermal));
    if (result == nullptr) return android::NO_MEMORY;
    *manager = result;
    return android::OK;
}

extern "C" void native_power_manager_destroy(NativePowerManager* manager) { delete manager; }

// Existing isInteractive projection is unchanged by the WakeLock interface migration.
extern "C" int32_t native_power_manager_is_interactive(NativePowerManager* manager,
                                                       uint8_t* interactive) {
    if (manager == nullptr || interactive == nullptr) return android::BAD_VALUE;
    android::Parcel data;
    android::Parcel reply;
    auto status = data.writeInterfaceToken(android::String16(u"android.os.IPowerManager"));
    if (status != android::OK) return status;
    status = manager->power->transact(android::IBinder::FIRST_CALL_TRANSACTION + 16, data, &reply);
    if (status != android::OK) return status;
    status = reply.readExceptionCode();
    if (status != android::OK) return status;
    bool value = false;
    status = reply.readBool(&value);
    if (status == android::OK) *interactive = static_cast<uint8_t>(value);
    return status;
}

extern "C" AIBinder* native_power_wake_lock_new_token() {
    return AIBinder_fromPlatformBinder(android::sp<android::BBinder>::make());
}
