// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// android.view.TunnelModeEnabledListener's existing SurfaceComposerClient boundary, without JNI.
#define LOG_TAG "TunnelModeEnabledListener"
#include <android/gui/BnTunnelModeEnabledListener.h>
#include <gui/SurfaceComposerClient.h>
#include <log/log.h>
#include <utils/Errors.h>
#include <utility>

namespace {
using android::SurfaceComposerClient;

class NativeListener final : public android::gui::BnTunnelModeEnabledListener {
public:
    NativeListener(void* context, bool (*dispatch)(void*, bool), void (*release)(void*))
          : mContext(context), mDispatch(dispatch), mRelease(release) {}

    android::binder::Status onTunnelModeEnabledChanged(bool enabled) override {
        // The Java JNI wrapper reports and clears a listener exception, then acknowledges
        // SurfaceFlinger's callback. The Rust trampoline has the same non-throwing contract.
        if (!mDispatch(mContext, enabled)) {
            ALOGE("TunnelModeEnabledListener.onTunnelModeEnabledChanged() failed.");
        }
        return android::binder::Status::ok();
    }

protected:
    ~NativeListener() override { mRelease(mContext); }

private:
    void* const mContext;
    bool (*const mDispatch)(void*, bool);
    void (*const mRelease)(void*);
};

struct Handle {
    android::sp<NativeListener> listener;
};
} // namespace

extern "C" void* native_tunnel_mode_listener_create(
        void* context, bool (*dispatch)(void*, bool), void (*release)(void*)) {
    auto listener = android::sp<NativeListener>::make(context, dispatch, release);
    return new Handle{std::move(listener)};
}

extern "C" int32_t native_tunnel_mode_listener_register(void* raw) {
    auto* handle = static_cast<Handle*>(raw);
    const android::status_t status = SurfaceComposerClient::addTunnelModeEnabledListener(
            handle->listener);
    return status;
}

extern "C" int32_t native_tunnel_mode_listener_unregister(void* raw) {
    auto* handle = static_cast<Handle*>(raw);
    const android::status_t status = SurfaceComposerClient::removeTunnelModeEnabledListener(
            handle->listener);
    return status;
}

extern "C" void native_tunnel_mode_listener_destroy(void* raw) {
    delete static_cast<Handle*>(raw);
}

extern "C" void native_tunnel_mode_listener_finalize(void* raw) {
    auto* handle = static_cast<Handle*>(raw);
    if (handle == nullptr) return;
    // Java's finalizer invokes unregister even if construction failed before register.
    (void)SurfaceComposerClient::removeTunnelModeEnabledListener(handle->listener);
    delete handle;
}
