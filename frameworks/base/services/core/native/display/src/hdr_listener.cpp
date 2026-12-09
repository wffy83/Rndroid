// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <android/gui/BnHdrLayerInfoListener.h>
#include <gui/SurfaceComposerClient.h>
#include <statslog.h>

namespace {
using android::IBinder;
using android::sp;
using android::SurfaceComposerClient;
using Callback = void (*)(void*, int32_t, int32_t, int32_t, float);
using Release = void (*)(void*);

class HdrListener final : public android::gui::BnHdrLayerInfoListener {
public:
    HdrListener(sp<IBinder> token, void* context, Callback callback, Release release)
          : mToken(std::move(token)), mContext(context), mCallback(callback), mRelease(release) {}

    android::binder::Status onHdrLayerInfoChanged(int32_t count, int32_t width, int32_t height,
                                                 int32_t, float ratio) override {
        mCallback(mContext, count, width, height, ratio);
        return android::binder::Status::ok();
    }

    ~HdrListener() override { mRelease(mContext); }

    const sp<IBinder> mToken;

private:
    void* mContext;
    Callback mCallback;
    Release mRelease;
};
}  // namespace

// ABI-INTEROP: SurfaceComposerClient::addHdrLayerInfoListener
extern "C" int32_t native_display_hdr_register(AIBinder* token, void* context, Callback callback,
                                               Release release, void** handle) {
    auto listener = sp<HdrListener>::make(AIBinder_toPlatformBinder(token), context, callback, release);
    auto status = SurfaceComposerClient::addHdrLayerInfoListener(listener->mToken, listener);
    if (status == android::OK) {
        *handle = new sp<HdrListener>(std::move(listener));
    }
    return status;
}

// ABI-INTEROP: SurfaceComposerClient::removeHdrLayerInfoListener
extern "C" int32_t native_display_hdr_unregister(void* handle) {
    auto* listener = static_cast<sp<HdrListener>*>(handle);
    auto status = SurfaceComposerClient::removeHdrLayerInfoListener((*listener)->mToken, *listener);
    delete listener;
    return status;
}

// ABI-INTEROP: stats_write
extern "C" void native_display_hbm_state_changed(int32_t display, int32_t state, int32_t reason) {
    android::util::stats_write(android::util::DISPLAY_HBM_STATE_CHANGED, display, state, reason);
}

// ABI-INTEROP: stats_write
extern "C" void native_display_hbm_brightness_changed(int32_t display, float brightness) {
    android::util::stats_write(android::util::DISPLAY_HBM_BRIGHTNESS_CHANGED, display, brightness);
}
