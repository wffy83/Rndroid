// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <cstddef>
#include <cstdint>
#include <string>

#if defined(__ANDROID__)
#include <android/binder_parcel.h>
#include <binder/IBinder.h>
#include <binder/IPCThreadState.h>
#include <binder/Trace.h>
#include <cutils/trace.h>
#include "parcel_internal.h"
#endif

// Keep this C ABI scalar-only: generated images never share C++ or Rust object layouts.
struct NativeFrameworkBinderDispatchRuntime {
    uint8_t inbound;
    uint8_t oneway;
    uint32_t flags;
};

extern "C" NativeFrameworkBinderDispatchRuntime native_framework_binder_dispatch_runtime() {
#if defined(__ANDROID__)
    auto* thread = android::IPCThreadState::selfOrNull();
    if (thread == nullptr || thread->getServingStackPointer() == nullptr) {
        return {0, 0, 0};
    }
    const auto flags = static_cast<uint32_t>(thread->getLastTransactionBinderFlags());
    return {1, static_cast<uint8_t>((flags & android::IBinder::FLAG_ONEWAY) != 0), flags};
#else
    return {0, 0, 0};
#endif
}

// The selected NDK class hook runs from ABBinder::onTransact, before interface-token validation.
// Its counterpart JavaBBinder::onTransact ALWAYS calls execTransact, including a same-process
// C++ BpInterface transaction with no serving stack. Do not confuse that Parcel entry with a
// direct Framework method/onTransact call, which does not pass through this hook.
extern "C" NativeFrameworkBinderDispatchRuntime native_framework_binder_dispatch_runtime_for_flags(
        uint32_t flags) {
#if defined(__ANDROID__)
    android::IPCThreadState::self(); // JavaBBinder creates it before entering execTransact.
    return {1, static_cast<uint8_t>((flags & android::IBinder::FLAG_ONEWAY) != 0), flags};
#else
    (void)flags;
    return {0, 0, 0};
#endif
}

extern "C" bool native_framework_binder_dispatch_trace_begin(const uint8_t* name,
                                                               size_t name_length) {
#if defined(__ANDROID__)
    if (name == nullptr || name_length == 0 || !atrace_is_tag_enabled(ATRACE_TAG_AIDL)) {
        return false;
    }
    // Generated names are immutable UTF-8 without a terminator. The libbinder trampoline takes
    // a C string, so retain a local terminator only across this synchronous call.
    const std::string trace_name(reinterpret_cast<const char*>(name), name_length);
    android::binder::atrace_begin(ATRACE_TAG_AIDL, trace_name.c_str());
    return true;
#else
    (void)name;
    (void)name_length;
    return false;
#endif
}

extern "C" void native_framework_binder_dispatch_trace_end() {
#if defined(__ANDROID__)
    android::binder::atrace_end(ATRACE_TAG_AIDL);
#endif
}

// AParcel's public NDK API deliberately does not expose the request-header work-source field.
// This narrow Framework-only bridge reads the existing libbinder Parcel after the generated stub
// has consumed its interface header, exactly where Binder.java reads it in execTransact finally.
extern "C" int32_t native_framework_binder_dispatch_read_calling_work_source_uid(
        const void* parcel) {
#if defined(__ANDROID__)
    const auto* native_parcel = static_cast<const AParcel*>(parcel);
    if (native_parcel == nullptr) {
        return android::IPCThreadState::kUnsetWorkSource;
    }
    return static_cast<int32_t>(native_parcel->get()->readCallingWorkSourceUid());
#else
    (void)parcel;
    return -1;
#endif
}
