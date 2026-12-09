/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include <android/net/BnNetdUnsolicitedEventListener.h>
#include <android/binder_libbinder.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <log/log.h>
#include <native_framework_binder_dispatch/dispatch.h>
#include <utils/StrongPointer.h>
#include <utils/String8.h>
#include <utils/String16.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

namespace {

struct Callbacks {
    const void* owner;
    void (*retain)(const void*);
    void (*release)(const void*);
    void* (*added)(const void*, const uint8_t*, size_t);
    bool (*report_failure)(void*, void*);
    const uint8_t* class_name;
    size_t class_name_length;
};
// A distinct AlertObserver instance uses the same original Base listener's ten no-op
// methods, overriding only quota. It never shares Updater's registered Binder identity.
struct AlertCallbacks {
    const void* owner;
    void (*retain)(const void*);
    void (*release)(const void*);
    void* (*quota)(const void*, const char16_t*, size_t, bool,
                    const char16_t*, size_t, bool);
    bool (*report_failure)(void*, void*);
    const uint8_t* class_name;
    size_t class_name_length;
};

struct TransactionName { const char* method; const char* trace; };
TransactionName transaction_name(uint32_t code) {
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

class TransactionScope;
thread_local TransactionScope* current_scope = nullptr;

class TransactionScope final {
public:
    TransactionScope(uint32_t code, const android::Parcel& data,
            android::Parcel* reply, uint32_t flags, const Callbacks& callbacks)
        : data_(data), reply_(reply), previous_(current_scope) {
        current_scope = this;
        const TransactionName name = transaction_name(code);
        if (name.method == nullptr) return;
        session_ = native_framework_binder_dispatch_platform_begin(
                reinterpret_cast<const uint8_t*>(name.trace), std::strlen(name.trace),
                callbacks.class_name, callbacks.class_name_length,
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

class BaseListener : public android::net::BnNetdUnsolicitedEventListener {
public:
    explicit BaseListener(Callbacks callbacks) : callbacks_(callbacks) {
        callbacks_.retain(callbacks_.owner);
    }
    ~BaseListener() override { callbacks_.release(callbacks_.owner); }

    android::status_t onTransact(uint32_t code, const android::Parcel& data,
            android::Parcel* reply, uint32_t flags) override {
        android::status_t result;
        bool uncaught;
        {
            TransactionScope scope(code, data, reply, flags, callbacks_);
            if (scope.entry_failed()) return android::UNKNOWN_TRANSACTION;
            result = android::net::BnNetdUnsolicitedEventListener::onTransact(
                    code, data, reply, flags);
            uncaught = scope.uncaught();
        }
        if (uncaught) {
            LOG_ALWAYS_FATAL("INetdUnsolicitedEventListener uncaught or unclassified failure");
        }
        return result;
    }

    android::binder::Status onInterfaceAdded(const std::string& iface) override {
        if (callbacks_.added == nullptr) return android::binder::Status::ok();
        void* failure = callbacks_.added(callbacks_.owner,
                reinterpret_cast<const uint8_t*>(iface.data()), iface.size());
        return report_callback_failure(failure);
    }

protected:
    android::binder::Status report_callback_failure(void* failure) {
        if (failure == nullptr) return android::binder::Status::ok();
        TransactionScope* scope = current_scope;
        if (callbacks_.report_failure(scope == nullptr ? nullptr : scope->session(), failure)) {
            return android::binder::Status::ok();
        }
        if (scope == nullptr) {
            LOG_ALWAYS_FATAL("BpfInterfaceMapUpdater listener failure outside Binder ingress");
        }
        scope->mark_uncaught();
        return android::binder::Status::fromStatusT(android::UNKNOWN_ERROR);
    }

public:
    // The original BaseNetdUnsolicitedEventListener leaves these ten events inert.
    android::binder::Status onInterfaceClassActivityChanged(bool, int32_t, int64_t,
            int32_t) override { return android::binder::Status::ok(); }
    android::binder::Status onQuotaLimitReached(const std::string&,
            const std::string&) override { return android::binder::Status::ok(); }
    android::binder::Status onInterfaceDnsServerInfo(const std::string&, int64_t,
            const std::vector<std::string>&) override { return android::binder::Status::ok(); }
    android::binder::Status onInterfaceAddressUpdated(const std::string&, const std::string&,
            int32_t, int32_t) override { return android::binder::Status::ok(); }
    android::binder::Status onInterfaceAddressRemoved(const std::string&, const std::string&,
            int32_t, int32_t) override { return android::binder::Status::ok(); }
    android::binder::Status onInterfaceRemoved(const std::string&) override {
        return android::binder::Status::ok();
    }
    android::binder::Status onInterfaceChanged(const std::string&, bool) override {
        return android::binder::Status::ok();
    }
    android::binder::Status onInterfaceLinkStateChanged(const std::string&, bool) override {
        return android::binder::Status::ok();
    }
    android::binder::Status onRouteChanged(bool, const std::string&, const std::string&,
            const std::string&) override { return android::binder::Status::ok(); }
    android::binder::Status onStrictCleartextDetected(int32_t,
            const std::string&) override { return android::binder::Status::ok(); }

private:
    const Callbacks callbacks_;
};

class AlertListener final : public BaseListener {
public:
    explicit AlertListener(AlertCallbacks callbacks)
        : BaseListener(Callbacks{callbacks.owner, callbacks.retain, callbacks.release,
                nullptr, callbacks.report_failure, callbacks.class_name,
                callbacks.class_name_length}), callbacks_(callbacks) {}

    android::binder::Status onQuotaLimitReached(const std::string& alertName,
            const std::string& ifName) override {
        // @utf8InCpp is the generated C++ method shape. Convert with the same mature
        // libutils UTF-8→UTF-16 path before handing the Java String values to Rust.
        const android::String16 alert(android::String8(alertName.data(), alertName.size()));
        const android::String16 iface(android::String8(ifName.data(), ifName.size()));
        return report_callback_failure(callbacks_.quota(callbacks_.owner,
                alert.string(), alert.size(), true, iface.string(), iface.size(), true));
    }

private:
    const AlertCallbacks callbacks_;
};

}  // namespace

// The original method-local listener has one lease for the caller. Netd may retain its
// Binder before the call returns (including a later failing return); no local rollback runs.
extern "C" AIBinder* native_base_netd_listener_create(Callbacks callbacks) {
    const android::sp<BaseListener> listener = android::sp<BaseListener>::make(callbacks);
    return AIBinder_fromPlatformBinder(listener);
}

extern "C" AIBinder* native_netstats_alert_listener_create(AlertCallbacks callbacks) {
    const android::sp<AlertListener> listener = android::sp<AlertListener>::make(callbacks);
    return AIBinder_fromPlatformBinder(listener);
}
