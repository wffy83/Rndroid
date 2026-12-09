// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/* ConnectivityService.systemReady's frozen V11 DNS resolver listener. */
#include <aidl/android/net/resolv/aidl/BnDnsResolverUnsolicitedEventListener.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>
#include <log/log.h>

#include <cstddef>
#include <cstdint>
#include <string>
#include <memory>

// ABI-EXISTING: Framework binder_process/src/proxy.cpp, no descriptor probe or new C entry.
extern "C" AParcel* native_framework_binder_proxy_prepare(AIBinder*, const uint16_t*, size_t);
extern "C" int32_t native_framework_binder_proxy_transact(
        AIBinder*, uint32_t, AParcel*, AParcel**, uint32_t, bool);

namespace {
using aidl::android::net::resolv::aidl::BnDnsResolverUnsolicitedEventListener;
using aidl::android::net::resolv::aidl::DnsHealthEventParcel;
using aidl::android::net::resolv::aidl::Nat64PrefixEventParcel;
using aidl::android::net::resolv::aidl::PrivateDnsValidationEventParcel;

struct Callbacks {
    const void* owner;
    void (*retain)(const void*);
    void (*release)(const void*);
    bool (*health)(const void*, int32_t, int32_t);
    bool (*nat64)(const void*, int32_t, int32_t, const uint8_t*, size_t, int32_t);
    bool (*validation)(const void*, int32_t, const uint8_t*, size_t,
                       const uint8_t*, size_t, int32_t, int32_t);
};

class Listener final : public BnDnsResolverUnsolicitedEventListener {
public:
    explicit Listener(Callbacks callbacks) : callbacks_(callbacks) {
        callbacks_.retain(callbacks_.owner);
    }
    ~Listener() override { callbacks_.release(callbacks_.owner); }

    ndk::ScopedAStatus onDnsHealthEvent(const DnsHealthEventParcel& event) override {
        if (!callbacks_.health(callbacks_.owner, event.netId, event.healthResult)) {
            ALOGE("ConnectivityService DNS health callback failed");
            return ndk::ScopedAStatus::fromExceptionCode(EX_ILLEGAL_STATE);
        }
        return ndk::ScopedAStatus::ok();
    }
    ndk::ScopedAStatus onNat64PrefixEvent(const Nat64PrefixEventParcel& event) override {
        if (!callbacks_.nat64(callbacks_.owner, event.netId, event.prefixOperation,
                reinterpret_cast<const uint8_t*>(event.prefixAddress.data()),
                event.prefixAddress.size(), event.prefixLength)) {
            ALOGE("ConnectivityService DNS NAT64 callback failed");
            return ndk::ScopedAStatus::fromExceptionCode(EX_ILLEGAL_STATE);
        }
        return ndk::ScopedAStatus::ok();
    }
    ndk::ScopedAStatus onPrivateDnsValidationEvent(
            const PrivateDnsValidationEventParcel& event) override {
        if (!callbacks_.validation(callbacks_.owner, event.netId,
                reinterpret_cast<const uint8_t*>(event.ipAddress.data()), event.ipAddress.size(),
                reinterpret_cast<const uint8_t*>(event.hostname.data()), event.hostname.size(),
                event.validation, event.protocol)) {
            ALOGE("ConnectivityService private DNS callback failed");
            return ndk::ScopedAStatus::fromExceptionCode(EX_ILLEGAL_STATE);
        }
        return ndk::ScopedAStatus::ok();
    }
private:
    Callbacks callbacks_;
};
}  // namespace

extern "C" void native_connectivity_register_dns_listener(AIBinder* resolver,
        Callbacks callbacks, int32_t* exception, int32_t* service_error,
        int32_t* transport_status, void* description_context,
        void (*describe)(void*, const uint8_t*, size_t)) {
    if (resolver == nullptr) {
        *exception = EX_NULL_POINTER;
        *service_error = *transport_status = 0;
        return;
    }
    // Stub.asInterface did not probe the descriptor. Retain the generated NDK listener, but
    // prepare this one original registration through the existing Framework proxy primitive.
    const auto listener = ndk::SharedRefBase::make<Listener>(callbacks);
    constexpr char16_t descriptor[] = u"android.net.IDnsResolver";
    ndk::ScopedAParcel request(native_framework_binder_proxy_prepare(resolver,
            reinterpret_cast<const uint16_t*>(descriptor), sizeof(descriptor) / 2 - 1));
    ndk::ScopedAParcel reply;
    binder_status_t transaction = AParcel_writeStrongBinder(request.get(), listener->asBinder().get());
    ndk::ScopedAStatus status;
    if (transaction == STATUS_OK) {
        // Frozen DNS resolver V11: FIRST_CALL_TRANSACTION + 12.
        transaction = native_framework_binder_proxy_transact(resolver, 13, request.get(),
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
