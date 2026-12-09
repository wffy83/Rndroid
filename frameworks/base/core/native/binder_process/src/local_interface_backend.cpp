// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <android/binder_libbinder.h>
#include <android-base/properties.h>
#include <mutex>
#include "ibinder_internal.h"
#include "native_framework_binder/plain_binder.h"

extern "C" void native_framework_binder_local_record_retain(const void*);
extern "C" void native_framework_binder_local_record_release(const void*);
extern "C" void native_framework_binder_proxy_record_destroy(void*);
extern "C" void native_framework_binder_allow_platform(const void*);
#if defined(__ANDROID__)
namespace native_framework_binder_dispatch {
bool isFrameworkJavaClass(const AIBinder_Class* clazz);
}
#endif

namespace {
// One key in the Framework Binder shared owner, not one per linked client image.
const char kLocalInterface = 0;
const char kBlockingProxy = 0;
void cleanupProxy(const void*, void* object, void*) {
    native_framework_binder_proxy_record_destroy(object);
}
struct Holder {
    std::mutex mutex;
    const void* record = nullptr;
    ~Holder() {
        if (record) native_framework_binder_local_record_release(record);
    }
};
void cleanup(const void*, void* object, void*) {
    delete static_cast<Holder*>(object);
}
}  // namespace

// One Framework proxy record per mature IBinder, shared with all Framework views. The caller's
// Binder reference keeps the attachment alive; there is no extra strong Binder backreference.
extern "C" const void* native_framework_binder_proxy_find(const void* raw, bool* proxy) {
    auto* binder = const_cast<android::IBinder*>(static_cast<const android::IBinder*>(raw));
    bool javaObject = native_framework::isPlainFrameworkBinder(binder);
    if (binder && binder->localBinder()) {
#if defined(__ANDROID__)
        if (!javaObject) {
            // Existing Java-equivalent NDK Stubs declare their Framework
            // execTransact ingress in their class constructor. Native/HAL NDK
            // classes do not install this hook. Only the shared Framework
            // installer sets it in this product; no descriptor lookup occurs.
            AIBinder* native = AIBinder_fromPlatformBinder(
                    android::sp<android::IBinder>::fromExisting(binder));
            auto* local = native == nullptr ? nullptr : native->asABBinder();
            javaObject = local && native_framework_binder_dispatch::isFrameworkJavaClass(local->getClass());
            if (native) AIBinder_decStrong(native);
        }
#endif
    }
    // javaObjectForIBinder returns the original Java Binder for this class
    // only. Every other nonnull object, including local C++ BBinder, is Proxy.
    *proxy = binder && !javaObject;
    return *proxy ? binder->findObject(&kBlockingProxy) : nullptr;
}
extern "C" const void* native_framework_binder_proxy_attach(const void* raw, void* record) {
    auto* binder = const_cast<android::IBinder*>(static_cast<const android::IBinder*>(raw));
    return binder->attachObject(&kBlockingProxy, record, nullptr, cleanupProxy);
}
extern "C" void native_framework_binder_allow_blocking_impl(AIBinder* raw) {
    auto binder = AIBinder_toPlatformBinder(raw);
    native_framework_binder_allow_platform(binder.get());
}
extern "C" bool native_framework_binder_debug_build() {
    // Build.TYPE's read-only backing property, no duplicate mutable Build state/cache.
    const auto type = android::base::GetProperty("ro.build.type", "unknown");
    return type == "userdebug" || type == "eng";
}

// Transfer one record reference on every outcome. IBinder retains the attachment until
// destruction. No transaction, new Binder object, driver thread or identity scope is involved.
extern "C" bool native_framework_binder_local_store(AIBinder* binder, const void* record) {
    auto target = AIBinder_toPlatformBinder(binder);
    if (!target || !target->localBinder()) {
        native_framework_binder_local_record_release(record);
        return false;
    }
    auto* holder = static_cast<Holder*>(target->findObject(&kLocalInterface));
    if (!holder) {
        auto* candidate = new Holder;
        holder = static_cast<Holder*>(target->attachObject(&kLocalInterface, candidate,
                                                         nullptr, cleanup));
        if (holder) delete candidate;
        else holder = candidate;
    }
    const void* previous;
    {
        std::lock_guard<std::mutex> lock(holder->mutex);
        previous = holder->record;
        holder->record = record;
    }
    // Foreign owner destruction can reenter Binder. Never run it under an attachment lock.
    if (previous) native_framework_binder_local_record_release(previous);
    return true;
}

extern "C" const void* native_framework_binder_local_acquire(AIBinder* binder) {
    auto target = AIBinder_toPlatformBinder(binder);
    if (!target || !target->localBinder()) return nullptr;
    auto* holder = static_cast<Holder*>(target->findObject(&kLocalInterface));
    if (!holder) return nullptr;
    std::lock_guard<std::mutex> lock(holder->mutex);
    if (holder->record) native_framework_binder_local_record_retain(holder->record);
    return holder->record;
}
