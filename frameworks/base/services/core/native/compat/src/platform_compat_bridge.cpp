// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_compat/platform_compat_bridge.h"

#include <android-base/properties.h>
#include <binder/IServiceManager.h>
#include <binder/Status.h>
#include <com/android/internal/compat/BnPlatformCompatNative.h>
#include <sys/auxv.h>
#include <sys/prctl.h>
#include <utils/String16.h>

#include <algorithm>
#include <cstring>
#include <memory>
#include <string>

namespace {

using ::android::binder::Status;
using ::com::android::internal::compat::BnPlatformCompatNative;

constexpr char kServiceName[] = "platform_compat_native";
constexpr size_t kErrorCapacity = 512;

int32_t memtagPropertyValue(const std::string& value) {
    if (value == "sync") {
        return NATIVE_COMPAT_MEMTAG_PROPERTY_SYNC;
    }
    if (value == "async") {
        return NATIVE_COMPAT_MEMTAG_PROPERTY_ASYNC;
    }
    if (value == "off") {
        return NATIVE_COMPAT_MEMTAG_PROPERTY_OFF;
    }
    return NATIVE_COMPAT_MEMTAG_PROPERTY_OTHER;
}

void copyError(const std::string& message, char* error, size_t capacity) {
    if (error == nullptr || capacity == 0) {
        return;
    }
    const size_t count = std::min(message.size(), capacity - 1);
    std::memcpy(error, message.data(), count);
    error[count] = '\0';
}

Status binderStatus(int32_t status, const char* error) {
    if (status == NATIVE_COMPAT_OK) {
        return Status::ok();
    }
    const std::string message = error == nullptr ? "Native PlatformCompat failure" : error;
    switch (status) {
        case NATIVE_COMPAT_SECURITY:
            return Status::fromExceptionCode(Status::EX_SECURITY,
                                             ::android::String8(message.c_str()));
        case NATIVE_COMPAT_ILLEGAL_ARGUMENT:
            return Status::fromExceptionCode(Status::EX_ILLEGAL_ARGUMENT,
                                             ::android::String8(message.c_str()));
        default:
            return Status::fromExceptionCode(Status::EX_TRANSACTION_FAILED,
                                             ::android::String8(message.c_str()));
    }
}

class NativePlatformCompatService final : public BnPlatformCompatNative {
public:
    explicit NativePlatformCompatService(const NativePlatformCompatCallbacks& callbacks)
          : mCallbacks(callbacks) {}

    ~NativePlatformCompatService() override {
        if (mCallbacks.drop_context != nullptr) {
            mCallbacks.drop_context(mCallbacks.context);
        }
    }

    Status reportChangeByPackageName(int64_t changeId, const std::string& packageName,
                                     int32_t userId) override {
        char error[kErrorCapacity] = {};
        const int32_t status = mCallbacks.report_change_by_package(mCallbacks.context, changeId,
                                                                   packageName.c_str(), userId,
                                                                   error, sizeof(error));
        return binderStatus(status, error);
    }

    Status reportChangeByUid(int64_t changeId, int32_t uid) override {
        char error[kErrorCapacity] = {};
        const int32_t status = mCallbacks.report_change_by_uid(mCallbacks.context, changeId, uid,
                                                               error, sizeof(error));
        return binderStatus(status, error);
    }

    Status isChangeEnabledByPackageName(int64_t changeId, const std::string& packageName,
                                        int32_t userId, bool* result) override {
        char error[kErrorCapacity] = {};
        const int32_t status =
                mCallbacks.is_change_enabled_by_package(mCallbacks.context, changeId,
                                                        packageName.c_str(), userId, result, error,
                                                        sizeof(error));
        return binderStatus(status, error);
    }

    Status isChangeEnabledByUid(int64_t changeId, int32_t uid, bool* result) override {
        char error[kErrorCapacity] = {};
        const int32_t status =
                mCallbacks.is_change_enabled_by_uid(mCallbacks.context, changeId, uid, result,
                                                    error, sizeof(error));
        return binderStatus(status, error);
    }

private:
    NativePlatformCompatCallbacks mCallbacks;
};

struct NativePlatformCompatServiceHandle {
    ::android::sp<NativePlatformCompatService> service;
    bool published = false;
};

} // namespace

extern "C" void* native_platform_compat_service_create(
        const NativePlatformCompatCallbacks* callbacks) {
    if (callbacks == nullptr || callbacks->context == nullptr ||
        callbacks->drop_context == nullptr || callbacks->report_change_by_package == nullptr ||
        callbacks->report_change_by_uid == nullptr ||
        callbacks->is_change_enabled_by_package == nullptr ||
        callbacks->is_change_enabled_by_uid == nullptr) {
        return nullptr;
    }
    auto handle = std::make_unique<NativePlatformCompatServiceHandle>();
    handle->service = ::android::sp<NativePlatformCompatService>::make(*callbacks);
    return handle.release();
}

extern "C" void native_platform_compat_service_destroy(void* opaque) {
    delete static_cast<NativePlatformCompatServiceHandle*>(opaque);
}

extern "C" int32_t native_platform_compat_service_publish(void* opaque, char* error,
                                                          size_t errorCapacity) {
    auto* handle = static_cast<NativePlatformCompatServiceHandle*>(opaque);
    if (handle == nullptr || handle->service == nullptr) {
        copyError("Native PlatformCompat service was not constructed", error, errorCapacity);
        return NATIVE_COMPAT_FAILED;
    }
    if (handle->published) {
        copyError("platform_compat_native is already published", error, errorCapacity);
        return NATIVE_COMPAT_FAILED;
    }
    const ::android::sp<::android::IServiceManager> serviceManager =
            ::android::defaultServiceManager();
    if (serviceManager == nullptr) {
        copyError("servicemanager is unavailable", error, errorCapacity);
        return NATIVE_COMPAT_FAILED;
    }
    const ::android::status_t status =
            serviceManager->addService(::android::String16(kServiceName), handle->service, false,
                                       ::android::IServiceManager::DUMP_FLAG_PRIORITY_DEFAULT);
    if (status != ::android::OK) {
        copyError("failed to publish platform_compat_native: " + std::to_string(status), error,
                  errorCapacity);
        return NATIVE_COMPAT_FAILED;
    }
    handle->published = true;
    return NATIVE_COMPAT_OK;
}

extern "C" bool native_platform_compat_is_debuggable_build() {
    return ::android::base::GetBoolProperty("ro.debuggable", false);
}

extern "C" bool native_platform_compat_is_final_build() {
    return ::android::base::GetProperty("ro.build.version.codename", "REL") == "REL";
}

extern "C" int32_t native_platform_compat_platform_target_sdk() {
    if (!native_platform_compat_is_final_build()) {
        return 10000; // Build.VERSION_CODES.CUR_DEVELOPMENT
    }
    return ::android::base::GetIntProperty<int32_t>("ro.build.version.sdk", 34);
}

extern "C" int32_t native_platform_compat_memtag_app_override(const char* packageName) {
    if (packageName == nullptr) {
        return NATIVE_COMPAT_MEMTAG_PROPERTY_INVALID;
    }
    return memtagPropertyValue(
            ::android::base::GetProperty("persist.arm64.memtag.app." + std::string(packageName),
                                         ""));
}

extern "C" int32_t native_platform_compat_memtag_app_default() {
    return memtagPropertyValue(
            ::android::base::GetProperty("persist.arm64.memtag.app_default", ""));
}

extern "C" int32_t native_platform_compat_memtag_default() {
    return memtagPropertyValue(::android::base::GetProperty("persist.arm64.memtag.default", ""));
}

extern "C" bool native_platform_compat_supports_memory_tagging() {
#if defined(__aarch64__)
    return (getauxval(AT_HWCAP2) & HWCAP2_MTE) != 0;
#else
    return false;
#endif
}

extern "C" bool native_platform_compat_supports_tagged_pointers() {
#if defined(__aarch64__)
    const int result = prctl(PR_GET_TAGGED_ADDR_CTRL, 0, 0, 0, 0);
    return result >= 0 && (result & PR_TAGGED_ADDR_ENABLE) != 0;
#else
    return false;
#endif
}
