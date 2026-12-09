// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include "native_framework_binder_dispatch/dispatch.h"

#include <cstdlib>

#if defined(__ANDROID__)
#include <android/binder_ibinder_platform.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>
#include "parcel_internal.h"
#include "ibinder_internal.h"
#endif

// The owner implementation is a platform-only Rust DSO. Keep this facade stateless and
// scalar-only, so a selected APEX endpoint dynamically reaches that same owner instead of
// packaging a second observer/configuration instance.
extern "C" void* native_framework_binder_dispatch_owner_begin(const uint8_t* trace_name,
                                                                size_t trace_name_length,
                                                                const uint8_t* binder_class,
                                                                size_t binder_class_length,
                                                                const uint8_t* method_name,
                                                                size_t method_name_length,
                                                                int32_t transaction_code);
extern "C" uint8_t native_framework_binder_dispatch_owner_mode(const void* session);
extern "C" void native_framework_binder_dispatch_owner_finish(void* session,
                                                                 const void* parcel,
                                                                 int32_t request_size,
                                                                 int32_t reply_size);
extern "C" uint8_t native_framework_binder_dispatch_owner_report_failure(
        void* session,
        uint8_t origin,
        int32_t exception,
        int32_t transaction,
        int32_t service_specific,
        bool remote_transport,
        const uint8_t* message,
        size_t message_length,
        const void* original);
extern "C" void native_framework_binder_dispatch_owner_end(void* session);
extern "C" bool native_framework_binder_dispatch_owner_report_oneway_exception(
        void* session, const void* original, bool remote_exception);
extern "C" void* native_framework_binder_dispatch_owner_preopen(
        const uint8_t* trace_name,
        size_t trace_name_length,
        const uint8_t* binder_class,
        size_t binder_class_length,
        const uint8_t* method_name,
        size_t method_name_length,
        int32_t transaction_code,
        uint32_t flags);
extern "C" uint8_t native_framework_binder_dispatch_owner_report_header_failure(
        void* session, void* reply, int32_t* result);
extern "C" void native_framework_binder_dispatch_owner_finish_preopened(
        void* session, const void* parcel, int32_t request_size, int32_t reply_size);
extern "C" void native_framework_binder_dispatch_owner_complete_preopened(
        void* session, const void* parcel, int32_t request_size, int32_t reply_size);

namespace {

#if defined(__ANDROID__)

constexpr uint8_t kInboundSynchronous = 1;
constexpr uint8_t kInboundOneway = 2;

struct HeaderHookContext {
    native_framework_binder_dispatch_before_interface_header before_interface_header;
    const void* interface_class;
    bool object_context;
};

void* OnBeforeInterfaceHeader(transaction_code_t code, const AParcel* in, AParcel* out,
                              binder_flags_t flags, binder_status_t* entryStatus, void* context) {
    const auto* hook = static_cast<const HeaderHookContext*>(context);
    if (hook == nullptr || hook->before_interface_header == nullptr) {
        return nullptr;
    }
    // ABBinder constructs the inbound AParcel with this same live Binder. Its
    // userdata is only borrowed here; no reference or destruction is transferred.
    // Class-context hooks still receive their original process-lifetime class.
    void* callbackContext = const_cast<void*>(hook->interface_class);
    if (hook->object_context && in != nullptr) {
        const auto* binder = const_cast<AParcel*>(in)->getBinder();
        if (binder != nullptr) {
            callbackContext = AIBinder_getUserData(const_cast<AIBinder*>(binder));
        }
    }
    void* const transaction = hook->before_interface_header(code, in, out, flags, callbackContext);
    if (transaction != nullptr && native_framework_binder_dispatch_owner_mode(transaction) == 3) {
        // Retain the original observer/AppOps-entry failure until the existing NDK completion
        // restores the original entry context and reports it. No token or body is evaluated.
        *entryStatus = STATUS_UNKNOWN_TRANSACTION;
    }
    return transaction;
}

int32_t ParcelSize(const AParcel* parcel) {
    return parcel != nullptr && parcel->get() != nullptr ? AParcel_getDataSize(parcel) : 0;
}

void ClearReply(AParcel* parcel) {
    if (parcel == nullptr || parcel->get() == nullptr) {
        return;
    }
    parcel->get()->setDataSize(0);
    parcel->get()->setDataPosition(0);
}

binder_status_t WriteSecurityException(AParcel* parcel) {
    if (parcel == nullptr || parcel->get() == nullptr) {
        return STATUS_BAD_VALUE;
    }
    AStatus* const status = AStatus_fromExceptionCode(EX_SECURITY);
    const binder_status_t result = AParcel_writeStatusHeader(parcel, status);
    AStatus_delete(status);
    return result;
}

binder_status_t OnInterfaceHeaderFailure(void* transaction, transaction_code_t,
                                         const AParcel* in, AParcel* out, binder_flags_t,
                                         void*) {
    // Binder.java catches the SecurityException before it clears/writes a synchronous reply, then
    // its finally ends trace and calls the observer. The shared owner preserves that order.
    binder_status_t result = STATUS_BAD_TYPE;
    const uint8_t mode = native_framework_binder_dispatch_owner_report_header_failure(
            transaction, out, &result);
    if (mode == kInboundSynchronous) {
        result = WriteSecurityException(out);
    } else if (mode == kInboundOneway) {
        result = STATUS_OK;
    }
    native_framework_binder_dispatch_owner_finish_preopened(transaction, in, ParcelSize(in),
                                                             ParcelSize(out));
    return result;
}

void OnTransactionComplete(void* transaction, transaction_code_t, const AParcel* in, AParcel* out,
                           binder_flags_t, binder_status_t, void*) {
    // A selected typed callback can claim this context without seeing either parcel. Its end
    // leaves the same owner's lease here: complete the actual sizes/finally before fatal escape.
    native_framework_binder_dispatch_owner_complete_preopened(transaction, in, ParcelSize(in),
                                                              ParcelSize(out));
}

#endif

}  // namespace

#if defined(__ANDROID__)
namespace native_framework_binder_dispatch {
// The installer and this classifier reside in the same Framework ELF. Compare
// this owner's actual callback trio, not a descriptor or any nonnull NDK hook.
bool isFrameworkJavaClass(const AIBinder_Class* clazz) {
    return clazz != nullptr &&
            clazz->transactionHooks.onBeforeInterfaceHeader == OnBeforeInterfaceHeader &&
            clazz->transactionHooks.onInterfaceHeaderFailure == OnInterfaceHeaderFailure &&
            clazz->transactionHooks.onTransactionComplete == OnTransactionComplete;
}
}  // namespace native_framework_binder_dispatch
#endif

extern "C" void native_framework_binder_dispatch_install_header_hooks(
        const void* interface_class,
        native_framework_binder_dispatch_before_interface_header before_interface_header,
        uint8_t context_kind) {
#if defined(__ANDROID__)
    if (interface_class == nullptr || before_interface_header == nullptr || context_kind > 2) {
        // A selected generated class can only call this with its newly-created class and static
        // callback. Continuing without those would silently drop the original entry semantics.
        std::abort();
    }
    // An NDK hook has typed AParcel parameters whereas the APEX ABI deliberately keeps them
    // opaque. The class is process-lifetime static, so this one immutable context safely retains
    // the callback and selected borrowing policy, never another dispatch owner or object root.
    auto* const context = new HeaderHookContext{
            before_interface_header, context_kind == 1 ? interface_class : nullptr,
            context_kind == 2};
    AIBinder_Class_TransactionHooks hooks{};
    hooks.onBeforeInterfaceHeader = OnBeforeInterfaceHeader;
    hooks.onInterfaceHeaderFailure = OnInterfaceHeaderFailure;
    hooks.onTransactionComplete = OnTransactionComplete;
    hooks.context = context;
    AIBinder_Class_setTransactionHooks(
            const_cast<AIBinder_Class*>(static_cast<const AIBinder_Class*>(interface_class)),
            &hooks);
#else
    (void)interface_class;
    (void)before_interface_header;
    (void)context_kind;
#endif
}

extern "C" void* native_framework_binder_dispatch_preopen(const uint8_t* trace_name,
                                                              size_t trace_name_length,
                                                              const uint8_t* binder_class,
                                                              size_t binder_class_length,
                                                              const uint8_t* method_name,
                                                              size_t method_name_length,
                                                              int32_t transaction_code,
                                                              uint32_t flags) {
    return native_framework_binder_dispatch_owner_preopen(
            trace_name, trace_name_length, binder_class, binder_class_length, method_name,
            method_name_length, transaction_code, flags);
}

extern "C" void* native_framework_binder_dispatch_begin(const uint8_t* trace_name,
                                                           size_t trace_name_length,
                                                           const uint8_t* binder_class,
                                                           size_t binder_class_length,
                                                           const uint8_t* method_name,
                                                           size_t method_name_length,
                                                           int32_t transaction_code) {
    return native_framework_binder_dispatch_owner_begin(trace_name, trace_name_length,
                                                         binder_class, binder_class_length,
                                                         method_name, method_name_length,
                                                         transaction_code);
}

extern "C" uint8_t native_framework_binder_dispatch_mode(const void* session) {
    return native_framework_binder_dispatch_owner_mode(session);
}

extern "C" void native_framework_binder_dispatch_finish(void* session,
                                                          const void* parcel,
                                                          int32_t request_size,
                                                          int32_t reply_size) {
    native_framework_binder_dispatch_owner_finish(session, parcel, request_size, reply_size);
}

extern "C" uint8_t native_framework_binder_dispatch_report_failure(void* session,
                                                                   uint8_t origin,
                                                                   int32_t exception,
                                                                   int32_t transaction,
                                                                   int32_t service_specific,
                                                                   bool remote_transport,
                                                                   const uint8_t* message,
                                                                   size_t message_length,
                                                                   const void* original) {
    return native_framework_binder_dispatch_owner_report_failure(
            session, origin, exception, transaction, service_specific, remote_transport,
            message, message_length, original);
}

extern "C" void native_framework_binder_dispatch_end(void* session) {
    native_framework_binder_dispatch_owner_end(session);
}

extern "C" void* native_framework_binder_dispatch_platform_begin(
        const uint8_t* trace_name, size_t trace_name_length,
        const uint8_t* binder_class, size_t binder_class_length,
        const uint8_t* method_name, size_t method_name_length,
        int32_t transaction_code, uint32_t flags) {
    // Reuse exactly the selected Framework scope, including same-process Parcel ingress.
    // Claim it immediately: only the C++ caller owns this session after begin returns.
    native_framework_binder_dispatch_owner_preopen(
            trace_name, trace_name_length, binder_class, binder_class_length,
            method_name, method_name_length, transaction_code, flags);
    return native_framework_binder_dispatch_owner_begin(
            trace_name, trace_name_length, binder_class, binder_class_length,
            method_name, method_name_length, transaction_code);
}

extern "C" bool native_framework_binder_dispatch_platform_report_exception(
        void* session, const void* original, bool remote_exception) {
    return native_framework_binder_dispatch_owner_report_oneway_exception(
            session, original, remote_exception);
}

extern "C" void native_framework_binder_dispatch_platform_end(
        void* session, const void* request, const void* reply) {
#if defined(__ANDROID__)
    const auto* in = static_cast<const android::Parcel*>(request);
    const auto* out = static_cast<const android::Parcel*>(reply);
    const AParcel borrowed = AParcel::readOnly(nullptr, in);
    native_framework_binder_dispatch_owner_finish(
            session, in == nullptr ? nullptr : &borrowed,
            in == nullptr ? 0 : static_cast<int32_t>(in->dataSize()),
            out == nullptr ? 0 : static_cast<int32_t>(out->dataSize()));
#else
    (void)request;
    (void)reply;
    native_framework_binder_dispatch_owner_finish(session, nullptr, 0, 0);
#endif
    native_framework_binder_dispatch_owner_end(session);
}

extern "C" void native_framework_binder_dispatch_clear_reply(void* parcel) {
#if defined(__ANDROID__)
    ClearReply(static_cast<AParcel*>(parcel));
#else
    (void)parcel;
#endif
}
