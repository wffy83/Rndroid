// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_appops/environment_bridge.h"

#include <binder/IServiceManager.h>
#include <com/android/internal/compat/IPlatformCompatNative.h>
#include <utils/String16.h>

#include <string>

namespace {

android::sp<com::android::internal::compat::IPlatformCompatNative> getPlatformCompat() {
    const android::sp<android::IBinder> binder = android::defaultServiceManager()->checkService(
            android::String16("platform_compat_native"));
    if (binder == nullptr) {
        return nullptr;
    }
    return android::interface_cast<com::android::internal::compat::IPlatformCompatNative>(binder);
}

int32_t statusError(const android::binder::Status& status) {
    if (status.isOk()) {
        return android::OK;
    }
    const android::status_t transaction_error = status.transactionError();
    return transaction_error == android::OK ? android::UNKNOWN_ERROR : transaction_error;
}

} // namespace

extern "C" int32_t native_appops_is_change_enabled_by_package(int64_t change_id,
                                                              const char* package_name,
                                                              int32_t user_id, int32_t* enabled) {
    if (package_name == nullptr || user_id < 0 || enabled == nullptr) {
        return android::BAD_VALUE;
    }
    const auto compat = getPlatformCompat();
    if (compat == nullptr) {
        return android::DEAD_OBJECT;
    }
    bool result = false;
    const android::binder::Status status =
            compat->isChangeEnabledByPackageName(change_id, std::string(package_name), user_id,
                                                 &result);
    if (!status.isOk()) {
        return statusError(status);
    }
    *enabled = result ? 1 : 0;
    return android::OK;
}

extern "C" int32_t native_appops_is_change_enabled_by_uid(int64_t change_id, int32_t uid,
                                                          int32_t* enabled) {
    if (uid < 0 || enabled == nullptr) {
        return android::BAD_VALUE;
    }
    const auto compat = getPlatformCompat();
    if (compat == nullptr) {
        return android::DEAD_OBJECT;
    }
    bool result = false;
    const android::binder::Status status = compat->isChangeEnabledByUid(change_id, uid, &result);
    if (!status.isOk()) {
        return statusError(status);
    }
    *enabled = result ? 1 : 0;
    return android::OK;
}
