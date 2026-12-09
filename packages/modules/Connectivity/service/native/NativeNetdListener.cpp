// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * ConnectivityService's original INetd listener on frozen V13 NDK AIDL transport.
 * The existing Framework proxy primitives preserve Stub.asInterface's no-descriptor-probe boundary.
 */
#include <aidl/android/net/BnNetdUnsolicitedEventListener.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>
#include <log/log.h>
#include <native_framework_binder_dispatch/dispatch.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>
#include <memory>
#include <mutex>

// ABI-EXISTING: Framework binder_process/src/proxy.cpp, not a descriptor-probing proxy.
extern "C" AParcel* native_framework_binder_proxy_prepare(AIBinder*, const uint16_t*, size_t);
extern "C" int32_t native_framework_binder_proxy_transact(
        AIBinder*, uint32_t, AParcel*, AParcel**, uint32_t, bool);

namespace {

struct Callbacks {
    const void* owner;
    void (*retain)(const void*);
    void (*release)(const void*);
    void* (*activity)(const void*, bool, int32_t, int64_t, int32_t);
    void* (*link_state)(const void*, const uint8_t*, size_t, bool);
    void* (*removed)(const void*, const uint8_t*, size_t);
    bool (*report_failure)(void*, void*);
};

struct TransactionName {
    const char* method;
    const char* trace;
};

TransactionName transaction_name(uint32_t code) {
    switch (code) {
        case 1:
            return {"onInterfaceClassActivityChanged",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceClassActivityChanged::server"};
        case 2:
            return {"onQuotaLimitReached",
                    "AIDL::java::INetdUnsolicitedEventListener::onQuotaLimitReached::server"};
        case 3:
            return {"onInterfaceDnsServerInfo",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceDnsServerInfo::server"};
        case 4:
            return {"onInterfaceAddressUpdated",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceAddressUpdated::server"};
        case 5:
            return {"onInterfaceAddressRemoved",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceAddressRemoved::server"};
        case 6:
            return {"onInterfaceAdded",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceAdded::server"};
        case 7:
            return {"onInterfaceRemoved",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceRemoved::server"};
        case 8:
            return {"onInterfaceChanged",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceChanged::server"};
        case 9:
            return {"onInterfaceLinkStateChanged",
                    "AIDL::java::INetdUnsolicitedEventListener::onInterfaceLinkStateChanged::server"};
        case 10:
            return {"onRouteChanged",
                    "AIDL::java::INetdUnsolicitedEventListener::onRouteChanged::server"};
        case 11:
            return {"onStrictCleartextDetected",
                    "AIDL::java::INetdUnsolicitedEventListener::onStrictCleartextDetected::server"};
        default:
            return {nullptr, nullptr};
    }
}

constexpr char kClass[] = "com.android.server.ConnectivityService$NetdCallback";

// The original Framework scope starts before NDK validates this class's token. No listener TLS
// or duplicate accounting lives here; the Framework owner's one token survives until NDK finally.
void* before_header(uint32_t code, const void*, void*, uint32_t flags, void*) {
    const TransactionName name = transaction_name(code);
    if (name.method == nullptr) return nullptr;
    return native_framework_binder_dispatch_preopen(
            reinterpret_cast<const uint8_t*>(name.trace), std::strlen(name.trace),
            reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
            reinterpret_cast<const uint8_t*>(name.method), std::strlen(name.method),
            static_cast<int32_t>(code), flags);
}

class NdkTransactionScope final {
public:
    explicit NdkTransactionScope(uint32_t code) {
        const TransactionName name = transaction_name(code);
        session_ = native_framework_binder_dispatch_begin(
                reinterpret_cast<const uint8_t*>(name.trace), std::strlen(name.trace),
                reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
                reinterpret_cast<const uint8_t*>(name.method), std::strlen(name.method),
                static_cast<int32_t>(code));
    }
    ~NdkTransactionScope() {
        // No Parcels are visible in a typed method. This releases only its claim; the existing
        // NDK completion records the real sizes and runs finally before any uncaught exit.
        native_framework_binder_dispatch_end(session_);
    }
    void* session() const { return session_; }
    NdkTransactionScope(const NdkTransactionScope&) = delete;
    NdkTransactionScope& operator=(const NdkTransactionScope&) = delete;
private:
    void* session_ = nullptr;
};

class NetdListener final : public aidl::android::net::BnNetdUnsolicitedEventListener {
public:
    explicit NetdListener(Callbacks callbacks) : callbacks_(callbacks) {
        callbacks_.retain(callbacks_.owner);
    }
    ~NetdListener() override { callbacks_.release(callbacks_.owner); }

    ndk::ScopedAStatus onInterfaceClassActivityChanged(bool active, int32_t transport,
            int64_t timestamp, int32_t uid) override {
        NdkTransactionScope scope(1);
        return complete(scope, callbacks_.activity(callbacks_.owner, active, transport, timestamp, uid));
    }
    ndk::ScopedAStatus onInterfaceLinkStateChanged(const std::string& iface,
            bool up) override {
        NdkTransactionScope scope(9);
        return complete(scope, callbacks_.link_state(callbacks_.owner,
                reinterpret_cast<const uint8_t*>(iface.data()), iface.size(), up));
    }
    ndk::ScopedAStatus onInterfaceRemoved(const std::string& iface) override {
        NdkTransactionScope scope(7);
        return complete(scope, callbacks_.removed(callbacks_.owner,
                reinterpret_cast<const uint8_t*>(iface.data()), iface.size()));
    }

    // These eight no-ops belong to the original BaseNetdUnsolicitedEventListener; they still
    // enter/complete their original observed Binder transaction, unlike an omitted callback.
    ndk::ScopedAStatus onQuotaLimitReached(const std::string&, const std::string&) override {
        return ignored(2);
    }
    ndk::ScopedAStatus onInterfaceDnsServerInfo(const std::string&, int64_t,
            const std::vector<std::string>&) override { return ignored(3); }
    ndk::ScopedAStatus onInterfaceAddressUpdated(const std::string&, const std::string&,
            int32_t, int32_t) override { return ignored(4); }
    ndk::ScopedAStatus onInterfaceAddressRemoved(const std::string&, const std::string&,
            int32_t, int32_t) override { return ignored(5); }
    ndk::ScopedAStatus onInterfaceAdded(const std::string&) override { return ignored(6); }
    ndk::ScopedAStatus onInterfaceChanged(const std::string&, bool) override { return ignored(8); }
    ndk::ScopedAStatus onRouteChanged(bool, const std::string&, const std::string&,
            const std::string&) override { return ignored(10); }
    ndk::ScopedAStatus onStrictCleartextDetected(int32_t, const std::string&) override {
        return ignored(11);
    }

protected:
    ndk::SpAIBinder createBinder() override {
        static std::once_flag installed;
        std::call_once(installed, [] {
            native_framework_binder_dispatch_install_header_hooks(
                    nativeBinderClassForConstruction(), before_header, 0);
        });
        // Configure the original generated class before its first AIBinder instance exists.
        return aidl::android::net::BnNetdUnsolicitedEventListener::createBinder();
    }

private:
    static ndk::ScopedAStatus ignored(uint32_t code) {
        const NdkTransactionScope scope(code);
        return ndk::ScopedAStatus::ok();
    }
    ndk::ScopedAStatus complete(const NdkTransactionScope& scope, void* failure) const {
        if (failure == nullptr) return ndk::ScopedAStatus::ok();
        if (callbacks_.report_failure(scope.session(), failure)) {
            return ndk::ScopedAStatus::ok();
        }
        // Preserve the actual failure until Framework/NDK finally has ended trace/accounting
        // and restored identity. The producer marks it uncaught; this is not oneway success.
        return ndk::ScopedAStatus::fromStatus(STATUS_UNKNOWN_ERROR);
    }
    const Callbacks callbacks_;
};

}  // namespace

// Original Stub.asInterface constructs without querying a descriptor. The borrowed target
// remains owned by its Context; the generated listener Binder retains exactly this CS callback.
extern "C" void native_connectivity_register_netd_listener(AIBinder* netd, Callbacks callbacks,
        int32_t* exception, int32_t* service_error, int32_t* transport_status,
        void* description_context, void (*describe)(void*, const uint8_t*, size_t)) {
    if (netd == nullptr) {
        *exception = EX_NULL_POINTER;
        *service_error = *transport_status = 0;
        return;
    }
    const auto listener = ndk::SharedRefBase::make<NetdListener>(callbacks);
    constexpr char16_t descriptor[] = u"android.net.INetd";
    ndk::ScopedAParcel request(native_framework_binder_proxy_prepare(netd,
            reinterpret_cast<const uint16_t*>(descriptor), sizeof(descriptor) / 2 - 1));
    ndk::ScopedAParcel reply;
    binder_status_t transaction = AParcel_writeStrongBinder(request.get(), listener->asBinder().get());
    ndk::ScopedAStatus status;
    if (transaction == STATUS_OK) {
        // Frozen netd V13: FIRST_CALL_TRANSACTION + 89.
        transaction = native_framework_binder_proxy_transact(netd, 90, request.get(),
                reply.getR(), 0, true);
    }
    if (transaction == STATUS_OK) transaction = AParcel_readStatusHeader(reply.get(), status.getR());
    if (transaction != STATUS_OK) status.set(AStatus_fromStatus(transaction));
    *exception = status.getExceptionCode();
    *service_error = status.getServiceSpecificError();
    *transport_status = status.getStatus();
    if (!status.isOk()) {
        const std::string description = status.getDescription();
        describe(description_context, reinterpret_cast<const uint8_t*>(description.data()),
                 description.size());
    }
}
