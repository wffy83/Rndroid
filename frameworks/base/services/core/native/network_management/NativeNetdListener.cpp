// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/* Original NMS INetd listener: all eleven events retain their generated Binder ingress. */
#include <android/net/BnNetdUnsolicitedEventListener.h>
#include <android/net/INetd.h>
#include <android/binder_libbinder.h>
#include <binder/IInterface.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <log/log.h>
#include <native_framework_binder_dispatch/dispatch.h>
#include <utils/StrongPointer.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

namespace {
struct View { const uint8_t* data; size_t size; };
struct Event {
    int32_t kind;
    bool flag;
    int32_t first_number;
    int32_t second_number;
    int64_t timestamp;
    View first;
    View second;
    View third;
    const View* list;
    size_t list_size;
};
struct Callbacks {
    const void* owner;
    void (*retain)(const void*);
    void (*release)(const void*);
    void* (*event)(const void*, const Event*);
    bool (*report_failure)(void*, void*);
};
View view(const std::string& value) {
    return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
}

class TransactionScope;
thread_local TransactionScope* current_scope = nullptr;
struct Name { const char* method; const char* trace; };
Name transaction_name(uint32_t code) {
    using Stub = android::net::BnNetdUnsolicitedEventListener;
    switch (code) {
#define NAME(method) case Stub::TRANSACTION_##method: return {#method, \
        "AIDL::java::INetdUnsolicitedEventListener::" #method "::server"};
        NAME(onInterfaceClassActivityChanged)
        NAME(onQuotaLimitReached)
        NAME(onInterfaceDnsServerInfo)
        NAME(onInterfaceAddressUpdated)
        NAME(onInterfaceAddressRemoved)
        NAME(onInterfaceAdded)
        NAME(onInterfaceRemoved)
        NAME(onInterfaceChanged)
        NAME(onInterfaceLinkStateChanged)
        NAME(onRouteChanged)
        NAME(onStrictCleartextDetected)
#undef NAME
        default: return {nullptr, nullptr};
    }
}
class TransactionScope final {
public:
    TransactionScope(uint32_t code, const android::Parcel& data,
            android::Parcel* reply, uint32_t flags)
        : data_(data), reply_(reply), previous_(current_scope) {
        current_scope = this;
        const Name name = transaction_name(code);
        if (name.method == nullptr) return;
        constexpr char kClass[] =
            "com.android.server.net.NetworkManagementService$NetdUnsolicitedEventListener";
        session_ = native_framework_binder_dispatch_platform_begin(
                reinterpret_cast<const uint8_t*>(name.trace), std::strlen(name.trace),
                reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
                reinterpret_cast<const uint8_t*>(name.method), std::strlen(name.method),
                static_cast<int32_t>(code), flags);
    }
    ~TransactionScope() {
        current_scope = previous_;
        if (session_ != nullptr) {
            native_framework_binder_dispatch_platform_end(session_, &data_, reply_);
        }
    }
    void* session() const { return session_; }
    bool entry_failed() const {
        return session_ != nullptr && native_framework_binder_dispatch_mode(session_) == 3;
    }
    void mark_uncaught() { uncaught_ = true; }
    bool uncaught() const { return uncaught_; }
private:
    const android::Parcel& data_;
    android::Parcel* reply_;
    TransactionScope* previous_;
    void* session_ = nullptr;
    bool uncaught_ = false;
};

class NetdListener final : public android::net::BnNetdUnsolicitedEventListener {
public:
    explicit NetdListener(Callbacks callbacks) : callbacks_(callbacks) {
        callbacks_.retain(callbacks_.owner);
    }
    ~NetdListener() override { callbacks_.release(callbacks_.owner); }
    android::status_t onTransact(uint32_t code, const android::Parcel& data,
            android::Parcel* reply, uint32_t flags) override {
        android::status_t result;
        bool uncaught;
        {
            TransactionScope scope(code, data, reply, flags);
            if (scope.entry_failed()) return android::UNKNOWN_TRANSACTION;
            result = android::net::BnNetdUnsolicitedEventListener::onTransact(
                    code, data, reply, flags);
            uncaught = scope.uncaught();
        }
        if (uncaught) LOG_ALWAYS_FATAL("NetworkManagement netd listener uncaught Throwable");
        return result;
    }
    android::binder::Status onInterfaceClassActivityChanged(bool active, int32_t label,
            int64_t timestamp, int32_t uid) override {
        return send(Event{0, active, label, uid, timestamp, {}, {}, {}, nullptr, 0});
    }
    android::binder::Status onQuotaLimitReached(const std::string& name,
            const std::string& iface) override {
        return send(Event{1, false, 0, 0, 0, view(name), view(iface), {}, nullptr, 0});
    }
    android::binder::Status onInterfaceDnsServerInfo(const std::string& iface, int64_t lifetime,
            const std::vector<std::string>& servers) override {
        std::vector<View> views;
        views.reserve(servers.size());
        for (const auto& server : servers) views.push_back(view(server));
        return send(Event{2, false, 0, 0, lifetime, view(iface), {}, {},
                views.data(), views.size()});
    }
    android::binder::Status onInterfaceAddressUpdated(const std::string& address,
            const std::string& iface, int32_t flags, int32_t scope) override {
        return send(Event{3, false, flags, scope, 0, view(address), view(iface), {}, nullptr, 0});
    }
    android::binder::Status onInterfaceAddressRemoved(const std::string& address,
            const std::string& iface, int32_t flags, int32_t scope) override {
        return send(Event{4, false, flags, scope, 0, view(address), view(iface), {}, nullptr, 0});
    }
    android::binder::Status onInterfaceAdded(const std::string& iface) override {
        return send(Event{5, false, 0, 0, 0, view(iface), {}, {}, nullptr, 0});
    }
    android::binder::Status onInterfaceRemoved(const std::string& iface) override {
        return send(Event{6, false, 0, 0, 0, view(iface), {}, {}, nullptr, 0});
    }
    android::binder::Status onInterfaceChanged(const std::string& iface, bool up) override {
        return send(Event{7, up, 0, 0, 0, view(iface), {}, {}, nullptr, 0});
    }
    android::binder::Status onInterfaceLinkStateChanged(const std::string& iface,
            bool up) override {
        return send(Event{8, up, 0, 0, 0, view(iface), {}, {}, nullptr, 0});
    }
    android::binder::Status onRouteChanged(bool updated, const std::string& route,
            const std::string& gateway, const std::string& iface) override {
        return send(Event{9, updated, 0, 0, 0,
                view(route), view(gateway), view(iface), nullptr, 0});
    }
    android::binder::Status onStrictCleartextDetected(int32_t uid,
            const std::string& hex) override {
        return send(Event{10, false, uid, 0, 0, view(hex), {}, {}, nullptr, 0});
    }
private:
    android::binder::Status send(const Event& event) const {
        void* failure = callbacks_.event(callbacks_.owner, &event);
        if (failure == nullptr) return android::binder::Status::ok();
        TransactionScope* scope = current_scope;
        if (callbacks_.report_failure(scope == nullptr ? nullptr : scope->session(), failure)) {
            return android::binder::Status::ok();
        }
        if (scope == nullptr) {
            LOG_ALWAYS_FATAL("NetworkManagement netd listener failed outside Binder ingress");
        }
        scope->mark_uncaught();
        return android::binder::Status::fromStatusT(android::UNKNOWN_ERROR);
    }
    const Callbacks callbacks_;
};
}  // namespace

extern "C" void native_network_management_register_netd_listener(AIBinder* netd,
        Callbacks callbacks, int32_t* exception, int32_t* service_error,
        int32_t* transport_status, void* description_context,
        void (*describe)(void*, const uint8_t*, size_t)) {
    if (netd == nullptr) {
        *exception = android::binder::Status::EX_NULL_POINTER;
        *service_error = 0;
        *transport_status = 0;
        return;
    }
    const android::sp<android::IBinder> binder = AIBinder_toPlatformBinder(netd);
    const android::sp<android::net::INetd> service =
            android::interface_cast<android::net::INetd>(binder);
    if (service == nullptr) {
        *exception = android::binder::Status::EX_NULL_POINTER;
        *service_error = 0;
        *transport_status = 0;
        return;
    }
    const android::sp<NetdListener> listener = android::sp<NetdListener>::make(callbacks);
    const android::binder::Status status = service->registerUnsolicitedEventListener(listener);
    *exception = status.exceptionCode();
    *service_error = status.serviceSpecificErrorCode();
    *transport_status = status.transactionError();
    if (!status.isOk()) {
        const android::String8 description = status.toString8();
        describe(description_context,
                reinterpret_cast<const uint8_t*>(description.c_str()), description.size());
    }
}

// These are NMS's original generated-INetd calls. The service, not this bridge, owns all
// mQuotaLock/mRulesLock ordering, permission checks, cache mutation and exception policy.
extern "C" void native_network_management_netd_call(AIBinder* netd, int32_t operation,
        int32_t first, int32_t second, int64_t bytes, const uint8_t* name, size_t name_length,
        bool* result,
        int32_t* exception, int32_t* service_error, int32_t* transport_status,
        void* description_context, void (*describe)(void*, const uint8_t*, size_t)) {
    android::binder::Status status;
    if (netd == nullptr) {
        status = android::binder::Status::fromExceptionCode(
                android::binder::Status::EX_NULL_POINTER);
    } else {
        const android::sp<android::net::INetd> service =
                android::interface_cast<android::net::INetd>(AIBinder_toPlatformBinder(netd));
        if (service == nullptr) {
            status = android::binder::Status::fromExceptionCode(
                    android::binder::Status::EX_NULL_POINTER);
        } else {
            const std::string value = name == nullptr ? std::string() :
                    std::string(reinterpret_cast<const char*>(name), name_length);
            switch (operation) {
                case 1: status = service->bandwidthEnableDataSaver(first != 0, result); break;
                case 2: status = service->firewallSetFirewallType(first); break;
                case 4: status = service->firewallSetUidRule(first, second,
                        static_cast<int32_t>(bytes)); break;
                case 5: status = service->bandwidthSetInterfaceQuota(value, bytes); break;
                case 6: status = service->bandwidthRemoveInterfaceQuota(value); break;
                case 7: status = service->bandwidthSetInterfaceAlert(value, bytes); break;
                case 8: status = service->bandwidthRemoveInterfaceAlert(value); break;
                case 9: status = service->bandwidthSetGlobalAlert(bytes); break;
                case 10: status = service->strictUidCleartextPenalty(first, second); break;
                default: status = android::binder::Status::fromExceptionCode(
                        android::binder::Status::EX_ILLEGAL_ARGUMENT);
            }
        }
    }
    *exception = status.exceptionCode();
    *service_error = status.serviceSpecificErrorCode();
    *transport_status = status.transactionError();
    if (!status.isOk()) {
        const android::String8 text = status.toString8();
        describe(description_context,
                reinterpret_cast<const uint8_t*>(text.c_str()), text.size());
    }
}
