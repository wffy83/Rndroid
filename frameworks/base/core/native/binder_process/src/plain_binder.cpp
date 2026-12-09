// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Framework Binder() tokens share the platform Binder lifetime/identity/death machinery.
// They are not NDK AIDL interfaces, and must not acquire an invented descriptor/header.
#include <android/binder_libbinder.h>
#include <new>
#include "native_framework_binder/plain_binder.h"

namespace native_framework {
namespace {
const char kPlainFrameworkBinderSubclass = 0;
}
bool PlainFrameworkBinder::checkSubclass(const void* subclassID) const {
    return subclassID == &kPlainFrameworkBinderSubclass;
}
bool isPlainFrameworkBinder(const android::IBinder* binder) {
    return binder != nullptr && binder->checkSubclass(&kPlainFrameworkBinderSubclass);
}
} // namespace native_framework

// Transfers exactly one AIBinder reference; the receiving client adopts it.
extern "C" AIBinder* native_framework_binder_new_token_impl() {
    return AIBinder_fromPlatformBinder(android::sp<native_framework::PlainFrameworkBinder>::make());
}

// JavaBBinderHolder caches the actual IBinder weakly. An ABpBinder is merely an
// NDK view: Parcel can retain the platform peer after that view is destroyed.
// Replace the former AIBinder_Weak allocation one-for-one, without a strong
// backreference, object table or changes to libbinder's weak-reference body.
// ABI-INTEROP: AIBinder_toPlatformBinder
extern "C" void* native_framework_binder_peer_weak_new(AIBinder* binder) {
    return new (std::nothrow) android::wp<android::IBinder>(AIBinder_toPlatformBinder(binder));
}
// Returns one owned NDK view of the SAME promoted platform peer, or null when
// that original weak peer has expired. Projection uses libbinder_ndk's cache.
// ABI-INTEROP: AIBinder_fromPlatformBinder
extern "C" AIBinder* native_framework_binder_peer_weak_promote(const void* weak) {
    const auto peer = static_cast<const android::wp<android::IBinder>*>(weak)->promote();
    return AIBinder_fromPlatformBinder(peer);
}
// ABI-INTEROP: Binder_destroy
extern "C" void native_framework_binder_peer_weak_delete(void* weak) {
    delete static_cast<android::wp<android::IBinder>*>(weak);
}
