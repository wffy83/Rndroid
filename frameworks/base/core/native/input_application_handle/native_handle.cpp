// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <native_input_application/handle.h>
#include <android/binder_libbinder.h>
#include <utils/Mutex.h>
#include <string>
#include <utility>

namespace {
android::Mutex gHandleMutex;
using Handle = std::shared_ptr<android::InputApplicationHandle>;

class NativeInputApplicationHandle final : public NativeInputApplicationClassSource {
public:
    NativeInputApplicationHandle(void* weakClass, NativeInputApplicationSource source)
          : mWeakClass(weakClass), mSource(source) {}
    ~NativeInputApplicationHandle() override { mSource.releaseWeak(mWeakClass); }

    bool updateInfo() override {
        const void* owner = mSource.promote(mWeakClass);
        if (owner == nullptr) return false;
        struct LocalRef {
            const void* owner;
            void (*release)(const void*);
            ~LocalRef() { release(owner); }
        } local{owner, mSource.releaseStrong};
        if (mInfo.token != nullptr) return true;
        mSource.read(owner, &mInfo, receiveFields);
        return mInfo.token != nullptr;
    }

    void withOriginalClass(void* context, NativeInputApplicationClassVisitor visitor) const override {
        const void* owner = mSource.promote(mWeakClass);
        struct LocalRef {
            const void* owner;
            void (*release)(const void*);
            ~LocalRef() { if (owner != nullptr) release(owner); }
        } local{owner, mSource.releaseStrong};
        // The original JNI invokes the callback even if NewLocalRef returns null.
        visitor(context, owner);
    }

private:
    static void receiveFields(void* context, const uint8_t* name, size_t length,
                              bool present, int64_t timeout, void* token) {
        auto& info = *static_cast<android::gui::InputApplicationInfo*>(context);
        info.name = present ? std::string(reinterpret_cast<const char*>(name), length) : "<null>";
        info.dispatchingTimeoutMillis = timeout;
        info.token = token != nullptr
                ? AIBinder_toPlatformBinder(static_cast<AIBinder*>(token)) : nullptr;
    }
    void* mWeakClass;
    NativeInputApplicationSource mSource;
};
} // namespace

// ABI-INTEROP: android_view_InputApplicationHandle_getHandle
extern "C" void* native_input_application_handle_acquire(
        void** slot, const void* borrowedClass, const NativeInputApplicationSource* source) {
    android::AutoMutex lock(gHandleMutex);
    if (*slot == nullptr) {
        *slot = new Handle(std::make_shared<NativeInputApplicationHandle>(
                source->makeWeak(borrowedClass), *source));
    }
    return new Handle(*static_cast<Handle*>(*slot));
}

// ABI-INTEROP: android_view_InputApplicationHandle_nativeDispose
extern "C" void native_input_application_handle_dispose(void** slot) {
    android::AutoMutex lock(gHandleMutex);
    if (*slot != nullptr) {
        auto* handle = static_cast<Handle*>(*slot);
        *slot = nullptr;
        delete handle;
    }
}

// ABI-INTEROP: android_view_InputApplicationHandle_getHandle
extern "C" void native_input_application_handle_release(void* ownedHandle) {
    delete static_cast<Handle*>(ownedHandle);
}

// ABI-INTEROP: NativeInputApplicationHandle::updateInfo
extern "C" void native_input_application_handle_snapshot(
        const void* borrowedHandle, void* context,
        void (*receive)(void*, void*, const uint8_t*, size_t, int64_t)) {
    const auto& handle = nativeInputApplicationHandle(borrowedHandle);
    handle->updateInfo();
    const auto& info = *handle->getInfo();
    // AIBinder_fromPlatformBinder transfers one strong NDK reference, adopted by
    // the synchronous Rust visitor; mInfo keeps its independent original sp.
    receive(context, info.token ? AIBinder_fromPlatformBinder(info.token) : nullptr,
            reinterpret_cast<const uint8_t*>(info.name.data()), info.name.size(),
            info.dispatchingTimeoutMillis);
}
