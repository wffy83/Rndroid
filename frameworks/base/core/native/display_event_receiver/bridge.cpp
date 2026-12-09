// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// DisplayEventReceiver's Native peer. libgui retains decoding/batching, libutils polling.
#include <gui/DisplayEventDispatcher.h>
#include <native_handler/runtime.h>

struct FrameRateOverrideValue { int32_t uid; float frameRateHz; };
struct FrameTimelineValue { int64_t vsyncId; int64_t deadline; int64_t expectedPresentationTime; };
struct VsyncEventDataValue {
    int64_t frameInterval;
    uint32_t preferredFrameTimelineIndex;
    uint32_t frameTimelinesLength;
    FrameTimelineValue frameTimelines[android::gui::VsyncEventData::kFrameTimelinesCapacity];
};
using Dispatch = void* (*)(void*, int32_t, int64_t, int64_t, int32_t, int64_t,
                          const FrameRateOverrideValue*, size_t);
using VsyncDispatch = void* (*)(void*, int64_t, int64_t, uint32_t, const VsyncEventDataValue*);
using Release = void (*)(void*);

class NativeDisplayEvents final : public android::DisplayEventDispatcher {
public:
    NativeDisplayEvents(const android::sp<android::Looper>& looper, const void* queue,
            void* context, Dispatch dispatch, VsyncDispatch vsyncDispatch, Release release,
            int32_t source, int32_t registration)
          : DisplayEventDispatcher(looper,
                    static_cast<android::gui::ISurfaceComposer::VsyncSource>(source),
                    static_cast<android::gui::ISurfaceComposer::EventRegistration>(registration)),
            mQueue(queue), mContext(context), mDispatch(dispatch), mVsyncDispatch(vsyncDispatch),
            mRelease(release) {}
    ~NativeDisplayEvents() override {
        mRelease(mContext);
        native_handler_runtime_queue_release(mQueue);
    }
private:
    const void* mQueue;
    void* mContext;
    Dispatch mDispatch;
    VsyncDispatch mVsyncDispatch;
    Release mRelease;
    void invoke(int32_t event, int64_t timestamp, android::PhysicalDisplayId id,
            int32_t argument, int64_t period, const FrameRateOverrideValue* values, size_t count,
            const char* operation) {
        if (void* failure = mDispatch(mContext, event, timestamp, static_cast<int64_t>(id.value),
                argument, period, values, count)) {
            native_handler_runtime_raise_native_callback_failure(mQueue, failure, operation);
        }
    }
    void dispatchHotplug(nsecs_t timestamp, android::PhysicalDisplayId id, bool connected) override {
        invoke(1, timestamp, id, connected, 0, nullptr, 0, "dispatchHotplug");
    }
    void dispatchModeChanged(nsecs_t timestamp, android::PhysicalDisplayId id,
            int32_t mode, nsecs_t period) override {
        invoke(2, timestamp, id, mode, period, nullptr, 0, "dispatchModeChanged");
    }
    void dispatchFrameRateOverrides(nsecs_t timestamp, android::PhysicalDisplayId id,
            std::vector<android::FrameRateOverride> overrides) override {
        std::vector<FrameRateOverrideValue> values;
        values.reserve(overrides.size());
        for (auto value : overrides) values.push_back({static_cast<int32_t>(value.uid), value.frameRateHz});
        // AOSP uses this message also for the override callback's exception.
        invoke(3, timestamp, id, 0, 0, values.data(), values.size(), "dispatchModeChanged");
    }
    void dispatchVsync(nsecs_t timestamp, android::PhysicalDisplayId id, uint32_t frame,
            android::gui::VsyncEventData data) override {
        // LocalDisplayAdapter does not override onVsync. Choreographer does, on this
        // existing Looper thread; never move the callback to a second worker.
        if (mVsyncDispatch == nullptr) return;
        VsyncEventDataValue value{};
        value.frameInterval = data.frameInterval;
        value.preferredFrameTimelineIndex = data.preferredFrameTimelineIndex;
        value.frameTimelinesLength = data.frameTimelinesLength;
        for (uint32_t i = 0; i < data.frameTimelinesLength; ++i) {
            value.frameTimelines[i] = {data.frameTimelines[i].vsyncId,
                    data.frameTimelines[i].deadlineTimestamp,
                    data.frameTimelines[i].expectedPresentationTime};
        }
        if (void* failure = mVsyncDispatch(mContext, timestamp, static_cast<int64_t>(id.value),
                frame, &value)) {
            native_handler_runtime_raise_native_callback_failure(mQueue, failure, "dispatchVsync");
        }
    }
    void dispatchNullEvent(nsecs_t, android::PhysicalDisplayId) override {}
};
namespace { const char kReceiverReference = 0; }

// Takes queue and context on every outcome, including initialization failure.
extern "C" void* native_display_events_create(const void* queue, void* context, Dispatch dispatch,
        VsyncDispatch vsyncDispatch, Release release, int32_t source, int32_t registration,
        int32_t* status) {
    auto* raw = static_cast<android::Looper*>(native_handler_runtime_acquire_platform_looper(queue));
    if (raw == nullptr) {
        release(context);
        native_handler_runtime_queue_release(queue);
        *status = android::NO_INIT;
        return nullptr;
    }
    auto looper = android::sp<android::Looper>::fromExisting(raw);
    native_handler_runtime_release_platform_looper(raw);
    auto receiver = android::sp<NativeDisplayEvents>::make(looper, queue, context, dispatch,
            vsyncDispatch, release, source, registration);
    *status = receiver->initialize();
    if (*status != android::NO_ERROR) return nullptr;
    receiver->incStrong(&kReceiverReference);
    return receiver.get();
}

extern "C" int32_t native_display_events_schedule_vsync(void* value) {
    return static_cast<NativeDisplayEvents*>(value)->scheduleVsync();
}

extern "C" int32_t native_display_events_latest_vsync(void* value, VsyncEventDataValue* output) {
    android::gui::ParcelableVsyncEventData latest;
    const auto status = static_cast<NativeDisplayEvents*>(value)->getLatestVsyncEventData(&latest);
    if (status != android::NO_ERROR) return status;
    const auto& data = latest.vsync;
    *output = {};
    output->frameInterval = data.frameInterval;
    output->preferredFrameTimelineIndex = data.preferredFrameTimelineIndex;
    output->frameTimelinesLength = data.frameTimelinesLength;
    for (uint32_t i = 0; i < data.frameTimelinesLength; ++i) {
        output->frameTimelines[i] = {data.frameTimelines[i].vsyncId,
                data.frameTimelines[i].deadlineTimestamp,
                data.frameTimelines[i].expectedPresentationTime};
    }
    return android::NO_ERROR;
}

extern "C" void native_display_events_release(void* value) {
    if (value == nullptr) return;
    auto* receiver = static_cast<NativeDisplayEvents*>(value);
    receiver->dispose(); // Remove FD before dropping the retained creation reference.
    receiver->decStrong(&kReceiverReference);
}
