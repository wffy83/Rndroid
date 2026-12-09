/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_observer.h"
#include "../FrameInfo.h"
#include "../FrameMetricsObserver.h"
#include <atomic>
#include <cstring>
#include <log/log.h>

namespace {
// Same JNI observer fields and three-slot SPSC ring. The original native
// notification keeps a weak Framework observer, never its whole Root strongly.
class NativeHardwareRendererObserver final : public android::uirenderer::FrameMetricsObserver {
public:
    NativeHardwareRendererObserver(const NativeHwuiObserverReference& callback, bool wait)
            : FrameMetricsObserver(wait), mCallback(callback) { mCallback.retain(mCallback.context); }
    ~NativeHardwareRendererObserver() override { mCallback.release(mCallback.context); }

    int getNextBuffer(int64_t* metrics, size_t length) {
        LOG_ALWAYS_FATAL_IF(length != kBufferSize, "Mismatched Java/Native FrameMetrics data format.");
        auto& entry = mRingBuffer[mNextInQueue];
        if (!entry.hasData.load()) return -1;
        std::memcpy(metrics, entry.buffer, sizeof(entry.buffer));
        const int dropped = entry.dropCount;
        mNextInQueue = (mNextInQueue + 1) % kRingSize;
        entry.hasData = false;
        return dropped;
    }
    void notify(const int64_t* stats) override {
        if (!mKeepListening) return;
        auto& entry = mRingBuffer[mNextFree];
        if (!entry.hasData.load()) {
            std::memcpy(entry.buffer, stats, sizeof(entry.buffer));
            entry.dropCount = mDroppedReports;
            mDroppedReports = 0;
            mNextFree = (mNextFree + 1) % kRingSize;
            entry.hasData = true;
            void* failure = nullptr;
            mKeepListening = mCallback.notify(mCallback.context, &failure);
            if (failure != nullptr) mCallback.pend_failure(failure);
        } else {
            // Original Java int counter overflow, without C++ signed-overflow UB.
            mDroppedReports = static_cast<int32_t>(static_cast<uint32_t>(mDroppedReports) + 1u);
        }
    }
private:
    static constexpr size_t kBufferSize = static_cast<size_t>(android::uirenderer::FrameInfoIndex::NumIndexes);
    static constexpr int kRingSize = 3;
    struct Notification {
        std::atomic_bool hasData{false};
        int64_t buffer[kBufferSize];
        int dropCount = 0;
    };
    const NativeHwuiObserverReference mCallback;
    bool mKeepListening = true;
    int mNextFree = 0;
    int mNextInQueue = 0;
    Notification mRingBuffer[kRingSize];
    int mDroppedReports = 0;
};
}
// ABI-INTEROP: android_graphics_HardwareRendererObserver_createObserver
void* native_hwui_observer_create(const NativeHwuiObserverReference* callback, bool wait) {
    auto* observer = new NativeHardwareRendererObserver(*callback, wait);
    // VirtualRefBasePtr's original constructor acquires this exact native object.
    observer->incStrong(nullptr);
    return static_cast<android::uirenderer::FrameMetricsObserver*>(observer);
}
// ABI-INTEROP: decStrong
void native_hwui_observer_release(void* value) {
    static_cast<android::uirenderer::FrameMetricsObserver*>(value)->decStrong(nullptr);
}
// ABI-INTEROP: android_graphics_HardwareRendererObserver_getNextBuffer
int32_t native_hwui_observer_get_next_buffer(void* value, int64_t* data, size_t length) {
    return static_cast<NativeHardwareRendererObserver*>(
            static_cast<android::uirenderer::FrameMetricsObserver*>(value))->getNextBuffer(data, length);
}
