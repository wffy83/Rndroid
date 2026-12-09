// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <gui/SurfaceComposerClient.h>
#include <gui/SurfaceControl.h>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace {
struct FrameJank {
    int64_t vsyncId;
    int32_t type;
};

struct JankCallback {
    const void* context;
    void (*retain)(const void*);
    void (*release)(const void*);
    void (*deliver)(const void*, const FrameJank*, size_t);
};

class SurfaceJankListener final : public android::JankDataListener {
public:
    explicit SurfaceJankListener(JankCallback callback) : mCallback(callback) {
        mCallback.retain(mCallback.context);
    }

    ~SurfaceJankListener() override {
        mCallback.release(mCallback.context);
    }

    void onJankDataAvailable(const std::vector<android::JankData>& jankData) override {
        std::vector<FrameJank> frames;
        frames.reserve(jankData.size());
        for (const auto& frame : jankData) {
            frames.push_back({frame.frameVsyncId, frame.jankType});
        }
        mCallback.deliver(mCallback.context, frames.data(), frames.size());
    }

private:
    const JankCallback mCallback;
};
} // namespace

// ABI-INTEROP: nativeAddJankDataListener, nativeCreateJankDataListenerWrapper
extern "C" void* native_surface_control_add_jank_listener(void* surface,
                                                          const JankCallback* callback) {
    auto listener = android::sp<SurfaceJankListener>::make(*callback);
    android::sp<android::SurfaceControl> target = static_cast<android::SurfaceControl*>(surface);
    android::TransactionCompletedListener::getInstance()->addJankListener(listener, target);
    listener->incStrong(nullptr);
    return listener.get();
}

// ABI-INTEROP: nativeRemoveJankDataListener
extern "C" void native_surface_control_remove_jank_listener(void* value) {
    auto* listener = static_cast<SurfaceJankListener*>(value);
    android::TransactionCompletedListener::getInstance()->removeJankListener(listener);
    listener->decStrong(nullptr);
}

// ABI-INTEROP: nativeSurfaceFlushJankData
extern "C" void native_surface_control_flush_jank_data(void* surface) {
    android::SurfaceComposerClient::Transaction::sendSurfaceFlushJankDataTransaction(
            static_cast<android::SurfaceControl*>(surface));
}

// ABI-INTEROP: nativeGetLayerId
extern "C" int32_t native_surface_control_jank_layer_id(void* surface) {
    return static_cast<android::SurfaceControl*>(surface)->getLayerId();
}
