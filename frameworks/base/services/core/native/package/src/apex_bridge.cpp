// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_package/apex_bridge.h"

#include <android/apex/ApexInfo.h>
#include <android/apex/ApexSessionParams.h>
#include <android/apex/IApexService.h>
#include <binder/IServiceManager.h>
#include <binder/Status.h>
#include <utils/String16.h>

#include <algorithm>
#include <cerrno>
#include <cstring>
#include <string>
#include <vector>

namespace {

void SetError(char* output, size_t output_size, const std::string& message) {
    if (output == nullptr || output_size == 0) {
        return;
    }
    const size_t copied = std::min(output_size - 1, message.size());
    std::memcpy(output, message.data(), copied);
    output[copied] = '\0';
}

android::sp<android::apex::IApexService> WaitForApexService(char* error_message,
                                                            size_t error_message_size) {
    android::sp<android::IServiceManager> service_manager = android::defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error_message, error_message_size, "servicemanager is unavailable");
        return nullptr;
    }
    android::sp<android::IBinder> binder =
            service_manager->waitForService(android::String16("apexservice"));
    android::sp<android::apex::IApexService> service =
            android::interface_cast<android::apex::IApexService>(binder);
    if (service == nullptr) {
        SetError(error_message, error_message_size, "apexservice is unavailable");
    }
    return service;
}

} // namespace

extern "C" int32_t native_package_get_staged_apex_infos(int32_t session_id,
                                                        const int32_t* child_session_ids,
                                                        size_t child_session_count, void* context,
                                                        NativePackageApexInfoCallback callback,
                                                        char* error_message,
                                                        size_t error_message_size) {
    if (callback == nullptr || (child_session_count != 0 && child_session_ids == nullptr)) {
        SetError(error_message, error_message_size, "invalid staged APEX bridge arguments");
        return -EINVAL;
    }

    android::sp<android::apex::IApexService> service =
            WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }

    android::apex::ApexSessionParams parameters;
    parameters.sessionId = session_id;
    if (child_session_count != 0) {
        parameters.childSessionIds.assign(child_session_ids,
                                          child_session_ids + child_session_count);
    }
    std::vector<android::apex::ApexInfo> infos;
    const android::binder::Status status = service->getStagedApexInfos(parameters, &infos);
    if (!status.isOk()) {
        if (status.exceptionCode() != android::binder::Status::EX_TRANSACTION_FAILED) {
            // ApexManager catches service-side exceptions and exposes an empty result.
            return 0;
        }
        SetError(error_message, error_message_size, status.toString8().c_str());
        return -EPIPE;
    }

    for (const android::apex::ApexInfo& info : infos) {
        callback(context, info.moduleName.c_str(), info.modulePath.c_str(), info.versionCode,
                 info.versionName.c_str(), info.hasClassPathJars ? 1 : 0);
    }
    return 0;
}

extern "C" int32_t native_package_get_active_apex_infos(void* context,
                                                        NativePackageActiveApexCallback callback,
                                                        char* error_message,
                                                        size_t error_message_size) {
    if (callback == nullptr) {
        SetError(error_message, error_message_size, "invalid active APEX bridge arguments");
        return -EINVAL;
    }
    android::sp<android::apex::IApexService> service =
            WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }

    std::vector<android::apex::ApexInfo> infos;
    const android::binder::Status status = service->getActivePackages(&infos);
    if (!status.isOk()) {
        SetError(error_message, error_message_size, status.toString8().c_str());
        return -EPIPE;
    }
    for (const android::apex::ApexInfo& info : infos) {
        callback(context, info.moduleName.c_str(), info.modulePath.c_str(),
                 info.preinstalledModulePath.c_str(), info.isFactory ? 1 : 0,
                 info.activeApexChanged ? 1 : 0);
    }
    return 0;
}

extern "C" int32_t native_package_get_all_apex_container_infos(
        void* context, NativePackageApexContainerCallback callback, char* error_message,
        size_t error_message_size) {
    if (callback == nullptr) {
        SetError(error_message, error_message_size, "invalid all-APEX bridge arguments");
        return -EINVAL;
    }
    android::sp<android::apex::IApexService> service =
            WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }

    std::vector<android::apex::ApexInfo> infos;
    const android::binder::Status status = service->getAllPackages(&infos);
    if (!status.isOk()) {
        SetError(error_message, error_message_size, status.toString8().c_str());
        return -EPIPE;
    }
    for (const android::apex::ApexInfo& info : infos) {
        callback(context, info.moduleName.c_str(), info.modulePath.c_str(), info.isFactory ? 1 : 0,
                 info.isActive ? 1 : 0);
    }
    return 0;
}
