// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// This C ABI is the sole cross-image entry point for selected Framework Binder Rust stubs. It is
// intentionally scalar-only: the platform owner retains all transaction/observer state and an
// APEX never shares Rust object layouts or copies that state.
#ifdef __cplusplus
extern "C" {
#endif

// The selected Rust AIDL class owns this callback; it only translates the concrete generated
// transaction code and actual driver flags into an opaque owner session. Parcel pointers are
// intentionally opaque across the image boundary.
typedef void* (*native_framework_binder_dispatch_before_interface_header)(
        uint32_t transaction_code, const void* in, void* out, uint32_t flags, void* context);

// Installs the opt-in NDK token-validation hooks while a selected generated class is initialized.
// The class remains owned by libbinder_ndk; the facade retains only its immutable generated
// callback pointer and the selected context kind: 0 retains the original null context,
// 1 borrows that same process-lifetime class, 2 borrows the inbound Binder's live userdata.
// It never retains transaction/observer state or an object reference.
void native_framework_binder_dispatch_install_header_hooks(
        const void* interface_class,
        native_framework_binder_dispatch_before_interface_header before_interface_header,
        uint8_t context_kind);

// Opens the original Framework entry scope before libbinder_ndk validates a selected interface
// token. A null return deliberately leaves direct/non-ingress invocations on their original path.
void* native_framework_binder_dispatch_preopen(const uint8_t* trace_name,
                                                size_t trace_name_length,
                                                const uint8_t* binder_class,
                                                size_t binder_class_length,
                                                const uint8_t* method_name,
                                                size_t method_name_length,
                                                int32_t transaction_code,
                                                uint32_t flags);

void* native_framework_binder_dispatch_begin(const uint8_t* trace_name,
                                              size_t trace_name_length,
                                              const uint8_t* binder_class,
                                              size_t binder_class_length,
                                              const uint8_t* method_name,
                                              size_t method_name_length,
                                              int32_t transaction_code);

uint8_t native_framework_binder_dispatch_mode(const void* session);

void native_framework_binder_dispatch_finish(void* session,
                                             const void* parcel,
                                             int32_t request_size,
                                             int32_t reply_size);

// original is a borrowed repr(C) Binder LocalException, never a Rust trait object or Parcel field.
// Return 1 requests Parcel's unencodable RuntimeException branch; 0 keeps ordinary Status handling.
uint8_t native_framework_binder_dispatch_report_failure(void* session,
                                                      uint8_t origin,
                                                      int32_t exception,
                                                      int32_t transaction,
                                                      int32_t service_specific,
                                                      bool remote_transport,
                                                      const uint8_t* message,
                                                      size_t message_length,
                                                      const void* original);

void native_framework_binder_dispatch_end(void* session);

// Opt-in entry for a Framework Java Stub migrated to a platform-C++ Bn implementation.
// Call from that Stub's onTransact, before the generated decoder, with the actual flags.
// This is NOT a hook for ordinary native/HAL Binders or direct local-interface calls.
void* native_framework_binder_dispatch_platform_begin(
        const uint8_t* trace_name, size_t trace_name_length,
        const uint8_t* binder_class, size_t binder_class_length,
        const uint8_t* method_name, size_t method_name_length,
        int32_t transaction_code, uint32_t flags);

// Borrows the original repr(C) Binder LocalException and its actual producer operations.
// remote_exception is producer-declared membership, never inferred from status/message text.
// Only a known RuntimeException/RemoteException on an oneway entry is caught and logged.
// False leaves ownership with the caller: unavailable readout, Error and synchronous calls
// are NOT converted to successful delivery. The caller must preserve their original failure.
bool native_framework_binder_dispatch_platform_report_exception(
        void* session, const void* original, bool remote_exception);

// Consumes the session once on the same thread, including failed dispatch. request/reply
// borrow the original android::Parcel objects, NOT AParcel. May use a null reply for oneway.
// The facade only adapts the borrowed representation; it neither copies nor recycles Parcels.
void native_framework_binder_dispatch_platform_end(
        void* session, const void* request, const void* reply);

// Binder.java clears a synchronous reply before serializing a caught service exception. The NDK
// Rust parcel API has no data-size reset, so this keeps the exact mutation at the narrow ABI.
void native_framework_binder_dispatch_clear_reply(void* parcel);

#ifdef __cplusplus
}
#endif
