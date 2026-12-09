/*
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
// Local Java Stub.asInterface branch only. Remote transactions stay on Framework BinderProxy.
#include <android/binder_libbinder.h>
#include <android/net/BnNetd.h>
#include <android/net/INetd.h>
#include <android/net/INetdUnsolicitedEventListener.h>
#include <android/net/TetherStatsParcel.h>
#include <binder/IBinder.h>
#include <binder/IInterface.h>
#include <binder/Status.h>
#include <utils/Errors.h>
#include <utils/String16.h>

#include <cstddef>
#include <cstdint>
#include <new>
#include <string>
#include <utility>
#include <vector>

namespace {
struct LocalNetd {
    explicit LocalNetd(android::sp<android::net::INetd> value)
        : service(std::move(value)) {}
    android::sp<android::net::INetd> service;
};
struct StatusOut { int32_t exception; int32_t transaction; int32_t service_error; };
struct TetherValue {
    const uint16_t* iface;
    size_t iface_length;
    int64_t rx_bytes;
    int64_t rx_packets;
    int64_t tx_bytes;
    int64_t tx_packets;
    int32_t if_index;
};
void report(const android::binder::Status& status, StatusOut* out, void* context,
        void (*emit)(void*, const uint8_t*, size_t)) {
    out->exception = status.exceptionCode();
    out->transaction = status.transactionError();
    out->service_error = status.serviceSpecificErrorCode();
    if (!status.isOk()) {
        const android::String8& message = status.exceptionMessage();
        emit(context, reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
    }
}
}  // namespace

// Null output with OK means remote Binder. No descriptor RPC or NDK class association occurs.
extern "C" int32_t native_netd_client_local(AIBinder* binder, void** output) {
    if (binder == nullptr || output == nullptr) return android::BAD_VALUE;
    *output = nullptr;
    const android::sp<android::IBinder> platform = AIBinder_toPlatformBinder(binder);
    if (platform == nullptr) return android::BAD_TYPE;
    const android::sp<android::IInterface> local =
            platform->queryLocalInterface(android::net::INetd::descriptor);
    if (local == nullptr) return android::OK;
    const android::sp<android::net::INetd> service =
            android::sp<android::net::INetd>::cast(local);
    if (service == nullptr) return android::BAD_TYPE;
    auto* manager = new (std::nothrow) LocalNetd(service);
    if (manager == nullptr) return android::NO_MEMORY;
    *output = manager;
    return android::OK;
}
extern "C" void native_netd_client_local_release(void* manager) {
    delete static_cast<LocalNetd*>(manager);
}
extern "C" uint32_t native_netd_client_transaction_code(int32_t method) {
    using Stub = android::net::BnNetd;
    switch (method) {
        case 1: return Stub::TRANSACTION_tetherGetStats;
        case 2: return Stub::TRANSACTION_bandwidthSetGlobalAlert;
        case 3: return Stub::TRANSACTION_registerUnsolicitedEventListener;
        case 4: return Stub::TRANSACTION_interfaceGetList;
        case 5: return Stub::TRANSACTION_networkSetPermissionForUser;
        case 6: return Stub::TRANSACTION_networkClearPermissionForUser;
        default: return 0;
    }
}
extern "C" void native_netd_client_tether_get_stats(const void* manager, void* entries,
        bool (*append)(void*, const TetherValue*), StatusOut* out, void* description,
        void (*emit)(void*, const uint8_t*, size_t)) {
    std::vector<android::net::TetherStatsParcel> values;
    const android::binder::Status status =
            static_cast<const LocalNetd*>(manager)->service->tetherGetStats(&values);
    report(status, out, description, emit);
    if (!status.isOk()) return;
    for (const auto& value : values) {
        // Generated C++ @utf8InCpp marshals this std::string as UTF-16 for Java.
        const android::String16 iface(value.iface.data(), value.iface.size());
        const TetherValue view{
            reinterpret_cast<const uint16_t*>(iface.string()), iface.size(),
            value.rxBytes, value.rxPackets, value.txBytes, value.txPackets, value.ifIndex,
        };
        if (!append(entries, &view)) break;
    }
}
extern "C" void native_netd_client_bandwidth_set_global_alert(const void* manager,
        int64_t bytes, StatusOut* out, void* description,
        void (*emit)(void*, const uint8_t*, size_t)) {
    report(static_cast<const LocalNetd*>(manager)->service->bandwidthSetGlobalAlert(bytes),
            out, description, emit);
}
extern "C" void native_netd_client_register_listener(const void* manager, AIBinder* listener,
        StatusOut* out, void* description,
        void (*emit)(void*, const uint8_t*, size_t)) {
    const android::sp<android::net::INetdUnsolicitedEventListener> observer =
            android::interface_cast<android::net::INetdUnsolicitedEventListener>(
                    AIBinder_toPlatformBinder(listener));
    report(static_cast<const LocalNetd*>(manager)->service
                   ->registerUnsolicitedEventListener(observer),
            out, description, emit);
}
extern "C" void native_netd_client_interface_get_list(const void* manager, void* names,
        bool (*append)(void*, const uint16_t*, size_t), StatusOut* out, void* description,
        void (*emit)(void*, const uint8_t*, size_t)) {
    std::vector<std::string> values;
    const android::binder::Status status =
            static_cast<const LocalNetd*>(manager)->service->interfaceGetList(&values);
    report(status, out, description, emit);
    if (!status.isOk()) return;
    for (const auto& value : values) {
        const android::String16 name(value.data(), value.size());
        if (!append(names, reinterpret_cast<const uint16_t*>(name.string()), name.size())) break;
    }
}
extern "C" void native_netd_client_network_set_permission_for_user(const void* manager,
        int32_t permission, const int32_t* uids, size_t length, StatusOut* out,
        void* description, void (*emit)(void*, const uint8_t*, size_t)) {
    std::vector<int32_t> values;
    if (length != 0) values.assign(uids, uids + length);
    report(static_cast<const LocalNetd*>(manager)->service
                   ->networkSetPermissionForUser(permission, values), out, description, emit);
}
extern "C" void native_netd_client_network_clear_permission_for_user(const void* manager,
        const int32_t* uids, size_t length, StatusOut* out,
        void* description, void (*emit)(void*, const uint8_t*, size_t)) {
    std::vector<int32_t> values;
    if (length != 0) values.assign(uids, uids + length);
    report(static_cast<const LocalNetd*>(manager)->service
                   ->networkClearPermissionForUser(values), out, description, emit);
}
