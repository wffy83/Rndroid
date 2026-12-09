// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <aidl/android/hardware/usb/gadget/BnUsbGadgetCallback.h>
#include <aidl/android/hardware/usb/gadget/IUsbGadget.h>
#include <android/binder_ibinder.h>
#include <android/binder_manager.h>
#include <android/binder_status.h>
#include <android/log.h>

#include <cstdint>
#include <memory>
#include <utility>

using aidl::android::hardware::usb::gadget::BnUsbGadgetCallback;
using aidl::android::hardware::usb::gadget::IUsbGadget;
using aidl::android::hardware::usb::gadget::Status;
using aidl::android::hardware::usb::gadget::UsbSpeed;

namespace {
constexpr char kServiceName[] = "android.hardware.usb.gadget.IUsbGadget/default";
constexpr char kTag[] = "UsbGadgetAidl";

enum NativeStatus : int32_t {
    kOk = 0,
    kRemoteException = 1,
    kFatalException = 2,
    kNotDeclared = 3,
};

struct Callbacks {
    void* context;
    void (*current_functions)(void*, int64_t, int32_t, int64_t);
    void (*set_functions)(void*, int64_t, int32_t, int64_t, uint8_t);
    void (*service_died)(void*);
    void (*release_context)(void*);
};

class CallbackContext final {
public:
    explicit CallbackContext(Callbacks callbacks) : callbacks_(callbacks) {}
    ~CallbackContext() { callbacks_.release_context(callbacks_.context); }

    void currentFunctions(int64_t functions, Status status, int64_t transaction_id) const {
        callbacks_.current_functions(callbacks_.context, functions,
                                     static_cast<int32_t>(status), transaction_id);
    }
    void setFunctions(int64_t functions, Status status, int64_t request, bool charging) const {
        callbacks_.set_functions(callbacks_.context, functions, static_cast<int32_t>(status),
                                 request, static_cast<uint8_t>(charging));
    }
    void serviceDied() const { callbacks_.service_died(callbacks_.context); }

private:
    Callbacks callbacks_;
};

class GadgetCallback final : public BnUsbGadgetCallback {
public:
    explicit GadgetCallback(std::shared_ptr<CallbackContext> context, int64_t request = 0,
                            bool charging = false)
          : context_(std::move(context)), request_(request), charging_(charging) {}

    ndk::ScopedAStatus setCurrentUsbFunctionsCb(int64_t functions, Status status,
                                                int64_t) override {
        context_->setFunctions(functions, status, request_, charging_);
        return ndk::ScopedAStatus::ok();
    }

    ndk::ScopedAStatus getCurrentUsbFunctionsCb(int64_t functions, Status status,
                                                int64_t transaction_id) override {
        context_->currentFunctions(functions, status, transaction_id);
        return ndk::ScopedAStatus::ok();
    }

    ndk::ScopedAStatus getUsbSpeedCb(UsbSpeed, int64_t) override {
        return ndk::ScopedAStatus::ok();
    }

    ndk::ScopedAStatus resetCb(Status, int64_t) override { return ndk::ScopedAStatus::ok(); }

private:
    std::shared_ptr<CallbackContext> context_;
    int64_t request_;
    bool charging_;
};

void binderDied(void* cookie) {
    static_cast<std::shared_ptr<CallbackContext>*>(cookie)->get()->serviceDied();
}

void binderUnlinked(void* cookie) {
    delete static_cast<std::shared_ptr<CallbackContext>*>(cookie);
}

struct Connection {
    std::shared_ptr<IUsbGadget> service;
    std::shared_ptr<CallbackContext> context;
    std::shared_ptr<GadgetCallback> callback;
    AIBinder_DeathRecipient* death = nullptr;
    void* death_cookie = nullptr;
    bool death_linked = false;

    ~Connection() {
        if (death != nullptr) {
            if (death_linked) {
                // The on-unlinked callback owns the per-link cookie. It runs only after any
                // in-flight death callback, so Rust may release a dead Connection immediately
                // after its android.fg handoff without racing that callback's context.
                const binder_status_t status = AIBinder_unlinkToDeath(
                        service->asBinder().get(), death, death_cookie);
                if (status != STATUS_OK && status != STATUS_NAME_NOT_FOUND) {
                    __android_log_print(ANDROID_LOG_ERROR, kTag,
                                        "unlinkToDeath failed during release: %d", status);
                }
            }
            AIBinder_DeathRecipient_delete(death);
            death = nullptr;
        }
    }
};

NativeStatus statusOf(const ndk::ScopedAStatus& status, const char* operation) {
    if (status.isOk()) return kOk;
    __android_log_print(ANDROID_LOG_ERROR, kTag, "%s: %s", operation,
                        status.getDescription().c_str());
    return status.getExceptionCode() == EX_TRANSACTION_FAILED ? kRemoteException : kFatalException;
}
}  // namespace

extern "C" void* native_usb_gadget_connect(Callbacks callbacks, int32_t* out_status) {
    if (out_status != nullptr) *out_status = kFatalException;
    if (callbacks.current_functions == nullptr || callbacks.set_functions == nullptr ||
        callbacks.service_died == nullptr || callbacks.release_context == nullptr) {
        if (callbacks.release_context != nullptr) callbacks.release_context(callbacks.context);
        return nullptr;
    }
    if (!AServiceManager_isDeclared(kServiceName)) {
        callbacks.release_context(callbacks.context);
        if (out_status != nullptr) *out_status = kNotDeclared;
        return nullptr;
    }
    ndk::SpAIBinder binder(AServiceManager_waitForService(kServiceName));
    auto service = IUsbGadget::fromBinder(binder);
    if (service == nullptr) {
        callbacks.release_context(callbacks.context);
        return nullptr;
    }
    auto connection = std::make_unique<Connection>();
    connection->service = std::move(service);
    connection->context = std::make_shared<CallbackContext>(callbacks);
    connection->callback = ndk::SharedRefBase::make<GadgetCallback>(connection->context);
    connection->death = AIBinder_DeathRecipient_new(binderDied);
    if (connection->death == nullptr) return nullptr;
    AIBinder_DeathRecipient_setOnUnlinked(connection->death, binderUnlinked);
    auto* death_cookie = new std::shared_ptr<CallbackContext>(connection->context);
    const binder_status_t linked = AIBinder_linkToDeath(connection->service->asBinder().get(),
                                                        connection->death,
                                                        death_cookie);
    if (linked != STATUS_OK) {
        __android_log_print(ANDROID_LOG_ERROR, kTag, "linkToDeath failed: %d", linked);
        // A failed link never owns the cookie and consequently cannot issue onBinderUnlinked.
        delete death_cookie;
        return nullptr;
    }
    connection->death_cookie = death_cookie;
    connection->death_linked = true;
    if (out_status != nullptr) *out_status = kOk;
    return connection.release();
}

extern "C" void native_usb_gadget_release(void* raw) {
    delete static_cast<Connection*>(raw);
}

extern "C" int32_t native_usb_gadget_get_current_functions(void* raw, int64_t transaction_id) {
    auto* connection = static_cast<Connection*>(raw);
    if (connection == nullptr) return kFatalException;
    return statusOf(connection->service->getCurrentUsbFunctions(connection->callback,
                                                                 transaction_id),
                    "getCurrentUsbFunctions failed");
}

extern "C" int32_t native_usb_gadget_set_current_functions(void* raw, int64_t functions,
                                                             int64_t timeout_millis,
                                                             int64_t transaction_id,
                                                             int64_t request, uint8_t charging) {
    auto* connection = static_cast<Connection*>(raw);
    if (connection == nullptr) return kFatalException;
    auto callback = ndk::SharedRefBase::make<GadgetCallback>(connection->context, request,
                                                              charging != 0);
    return statusOf(connection->service->setCurrentUsbFunctions(
                            functions, callback, timeout_millis, transaction_id),
                    "setCurrentUsbFunctions failed");
}
