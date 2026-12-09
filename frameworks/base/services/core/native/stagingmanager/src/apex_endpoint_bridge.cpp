// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_stagingmanager/apex_endpoint_bridge.h"

#include <ApexProperties.sysprop.h>
#include <android/apex/ApexInfoList.h>
#include <android/apex/ApexSessionInfo.h>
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

using android::apex::ApexSessionInfo;
using android::apex::IApexService;

void SetError(char* output, size_t output_size, const std::string& message) {
    if (output == nullptr || output_size == 0) {
        return;
    }
    const size_t copied = std::min(output_size - 1, message.size());
    std::memcpy(output, message.data(), copied);
    output[copied] = '\0';
}

android::sp<IApexService> WaitForApexService(char* error_message, size_t error_message_size) {
    const android::sp<android::IServiceManager> service_manager = android::defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error_message, error_message_size, "servicemanager is unavailable");
        return nullptr;
    }
    const android::sp<android::IBinder> binder =
            service_manager->waitForService(android::String16("apexservice"));
    const android::sp<IApexService> service = android::interface_cast<IApexService>(binder);
    if (service == nullptr) {
        SetError(error_message, error_message_size, "apexservice is unavailable");
    }
    return service;
}

int32_t StatusResult(const android::binder::Status& status, char* error_message,
                     size_t error_message_size) {
    if (status.isOk()) {
        return 0;
    }
    SetError(error_message, error_message_size, status.toString8().c_str());
    return status.exceptionCode() == android::binder::Status::EX_TRANSACTION_FAILED ? -EPIPE
                                                                                    : -EREMOTEIO;
}

uint32_t StateFlags(const ApexSessionInfo& session) {
    uint32_t flags = 0;
    flags |= session.isUnknown ? NATIVE_STAGING_APEX_UNKNOWN : 0;
    flags |= session.isVerified ? NATIVE_STAGING_APEX_VERIFIED : 0;
    flags |= session.isStaged ? NATIVE_STAGING_APEX_STAGED : 0;
    flags |= session.isActivated ? NATIVE_STAGING_APEX_ACTIVATED : 0;
    flags |= session.isRevertInProgress ? NATIVE_STAGING_APEX_REVERT_IN_PROGRESS : 0;
    flags |= session.isActivationFailed ? NATIVE_STAGING_APEX_ACTIVATION_FAILED : 0;
    flags |= session.isSuccess ? NATIVE_STAGING_APEX_SUCCESS : 0;
    flags |= session.isReverted ? NATIVE_STAGING_APEX_REVERTED : 0;
    flags |= session.isRevertFailed ? NATIVE_STAGING_APEX_REVERT_FAILED : 0;
    return flags;
}

void SendSession(void* context, NativeStagingApexSessionCallback callback,
                 const ApexSessionInfo& session) {
    callback(context, session.sessionId, StateFlags(session), session.crashingNativeProcess.c_str(),
             session.errorMessage.c_str());
}

} // namespace

extern "C" uint8_t native_staging_apex_is_supported() {
    // ApexManager selects ApexManagerImpl versus ApexManagerFlattenedApex with this same
    // generated sysprop. Do not derive support from a Package scan or cache the result here.
    return android::sysprop::ApexProperties::updatable().value_or(false) ? 1 : 0;
}

extern "C" int32_t native_staging_apex_ensure_ready(char* error_message,
                                                    size_t error_message_size) {
    return WaitForApexService(error_message, error_message_size) == nullptr ? -ENODEV : 0;
}

extern "C" int32_t native_staging_apex_submit_session(
        int32_t session_id, const int32_t* child_session_ids, size_t child_session_count,
        int32_t rollback_id, uint8_t is_rollback, uint8_t has_rollback_enabled, char* error_message,
        size_t error_message_size) {
    if (child_session_count != 0 && child_session_ids == nullptr) {
        SetError(error_message, error_message_size, "child session IDs are missing");
        return -EINVAL;
    }
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    android::apex::ApexSessionParams parameters;
    parameters.sessionId = session_id;
    if (child_session_count != 0) {
        parameters.childSessionIds.assign(child_session_ids,
                                          child_session_ids + child_session_count);
    }
    parameters.rollbackId = rollback_id;
    parameters.isRollback = is_rollback != 0;
    parameters.hasRollbackEnabled = has_rollback_enabled != 0;
    android::apex::ApexInfoList ignored_packages;
    return StatusResult(service->submitStagedSession(parameters, &ignored_packages), error_message,
                        error_message_size);
}

extern "C" int32_t native_staging_apex_mark_session_ready(int32_t session_id, char* error_message,
                                                          size_t error_message_size) {
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    return service == nullptr ? -ENODEV
                              : StatusResult(service->markStagedSessionReady(session_id),
                                             error_message, error_message_size);
}

extern "C" int32_t native_staging_apex_get_session(int32_t session_id, void* context,
                                                   NativeStagingApexSessionCallback callback,
                                                   char* error_message, size_t error_message_size) {
    if (context == nullptr || callback == nullptr) {
        SetError(error_message, error_message_size, "session callback is missing");
        return -EINVAL;
    }
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    ApexSessionInfo session;
    const int32_t result = StatusResult(service->getStagedSessionInfo(session_id, &session),
                                        error_message, error_message_size);
    if (result == 0) {
        SendSession(context, callback, session);
    }
    return result;
}

extern "C" int32_t native_staging_apex_get_sessions(void* context,
                                                    NativeStagingApexSessionCallback callback,
                                                    char* error_message,
                                                    size_t error_message_size) {
    if (context == nullptr || callback == nullptr) {
        SetError(error_message, error_message_size, "session callback is missing");
        return -EINVAL;
    }
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    std::vector<ApexSessionInfo> sessions;
    const int32_t result =
            StatusResult(service->getSessions(&sessions), error_message, error_message_size);
    if (result == 0) {
        for (const ApexSessionInfo& session : sessions) {
            SendSession(context, callback, session);
        }
    }
    return result;
}

extern "C" int32_t native_staging_apex_abort_session(int32_t session_id, char* error_message,
                                                     size_t error_message_size) {
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    return service == nullptr ? -ENODEV
                              : StatusResult(service->abortStagedSession(session_id), error_message,
                                             error_message_size);
}

extern "C" int32_t native_staging_apex_revert_active_sessions(char* error_message,
                                                              size_t error_message_size) {
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    return service == nullptr
            ? -ENODEV
            : StatusResult(service->revertActiveSessions(), error_message, error_message_size);
}

extern "C" int32_t native_staging_apex_mark_session_successful(int32_t session_id,
                                                               char* error_message,
                                                               size_t error_message_size) {
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    return service == nullptr ? -ENODEV
                              : StatusResult(service->markStagedSessionSuccessful(session_id),
                                             error_message, error_message_size);
}

extern "C" int32_t native_staging_apex_mark_boot_completed(char* error_message,
                                                           size_t error_message_size) {
    const android::sp<IApexService> service = WaitForApexService(error_message, error_message_size);
    return service == nullptr
            ? -ENODEV
            : StatusResult(service->markBootCompleted(), error_message, error_message_size);
}
