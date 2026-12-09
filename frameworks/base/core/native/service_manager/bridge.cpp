// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <android/os/IServiceManager.h>
#include <android-base/properties.h>
#include <binder/ProcessState.h>
#include <binder/IServiceManager.h>
#include <log/log_event_list.h>
#include <string>
#include "native_service_manager.h"

using Manager = android::sp<android::os::IServiceManager>;
extern "C" void native_framework_binder_allow_platform(const void*);
extern "C" bool native_framework_binder_proxy_begin(const void*, uint32_t);
extern "C" void* native_service_manager_context() {
    auto binder = android::ProcessState::self()->getContextObject(nullptr);
    native_framework_binder_allow_platform(binder.get());
    return new Manager(android::interface_cast<android::os::IServiceManager>(binder));
}
extern "C" void native_service_manager_release_context(void* context) {
    delete static_cast<Manager*>(context);
}
// The Rust Framework owner uses the Binder of this SAME cached IServiceManager
// proxy for its original Java getDeclaredInstances wire, not another lookup/cache.
// ABI-INTEROP: IInterface::asBinder, AIBinder_fromPlatformBinder
extern "C" AIBinder* native_service_manager_as_binder(void* context) {
    const auto& manager = *static_cast<Manager*>(context);
    return manager == nullptr ? nullptr
            : AIBinder_fromPlatformBinder(android::IInterface::asBinder(manager));
}
extern "C" void native_service_manager_add(void* context, const uint8_t* name,
        size_t length, AIBinder* service, bool allowIsolated, int32_t dumpPriority,
        native_service_status_result callback, void* callbackContext) {
    const auto& manager = *static_cast<Manager*>(context);
    if (manager) native_framework_binder_proxy_begin(android::IInterface::asBinder(manager).get(), 0);
    const auto status = manager == nullptr
            ? android::binder::Status::fromExceptionCode(
                    android::binder::Status::EX_NULL_POINTER, "ServiceManager context object is null")
            : manager->addService(length == 0 ? std::string()
                    : std::string(reinterpret_cast<const char*>(name), length),
                    AIBinder_toPlatformBinder(service), allowIsolated, dumpPriority);
    const auto& message = status.exceptionMessage();
    const native_service_status view = {
        status.exceptionCode(), status.transactionError(), status.serviceSpecificErrorCode(),
        reinterpret_cast<const uint8_t*>(message.c_str()), message.size(),
    };
    callback(callbackContext, &view);
}
extern "C" void native_service_manager_check(void* context, const uint8_t* name,
        size_t length, native_service_lookup_result callback, void* callbackContext) {
    const auto& manager = *static_cast<Manager*>(context);
    if (manager) native_framework_binder_proxy_begin(android::IInterface::asBinder(manager).get(), 0);
    android::sp<android::IBinder> result;
    const auto status = manager == nullptr
            ? android::binder::Status::fromExceptionCode(
                    android::binder::Status::EX_NULL_POINTER, "ServiceManager context object is null")
            : manager->checkService(length == 0 ? std::string()
                    : std::string(reinterpret_cast<const char*>(name), length), &result);
    const auto& message = status.exceptionMessage();
    const native_service_status view = {
        status.exceptionCode(), status.transactionError(), status.serviceSpecificErrorCode(),
        reinterpret_cast<const uint8_t*>(message.c_str()), message.size(),
    };
    callback(callbackContext, &view, status.isOk() ? AIBinder_fromPlatformBinder(result) : nullptr);
}
extern "C" void native_service_manager_is_declared(void* context, const uint8_t* name,
        size_t length, native_service_declaration_result callback, void* callbackContext) {
    const auto& manager = *static_cast<Manager*>(context);
    if (manager) native_framework_binder_proxy_begin(android::IInterface::asBinder(manager).get(), 0);
    bool declared = false;
    const auto status = manager == nullptr
            ? android::binder::Status::fromExceptionCode(
                    android::binder::Status::EX_NULL_POINTER, "ServiceManager context object is null")
            : manager->isDeclared(length == 0 ? std::string()
                    : std::string(reinterpret_cast<const char*>(name), length), &declared);
    const auto& message = status.exceptionMessage();
    const native_service_status view = {
        status.exceptionCode(), status.transactionError(), status.serviceSpecificErrorCode(),
        reinterpret_cast<const uint8_t*>(message.c_str()), message.size(),
    };
    callback(callbackContext, &view, declared);
}
extern "C" int32_t native_service_manager_property(const char* name, int32_t fallback) {
    return android::base::GetIntProperty<int32_t>(name, fallback);
}
extern "C" void native_service_manager_slow(int32_t duration, const char* name, size_t length) {
    android_log_context log = create_android_logger(230001);
    android_log_write_list_begin(log);
    android_log_write_int32(log, duration);
    android_log_write_string8_len(log, name, length);
    android_log_write_list_end(log);
    android_log_write_list(log, LOG_ID_EVENTS);
    android_log_destroy(&log);
}
extern "C" void native_service_manager_stats(int32_t count, int32_t duration, int32_t interval) {
    android_log_context log = create_android_logger(230000);
    android_log_write_list_begin(log);
    android_log_write_int32(log, count);
    android_log_write_int32(log, duration);
    android_log_write_int32(log, interval);
    android_log_write_list_end(log);
    android_log_write_list(log, LOG_ID_EVENTS);
    android_log_destroy(&log);
}
