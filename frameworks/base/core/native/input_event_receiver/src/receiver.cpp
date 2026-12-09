/*
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */

#define LOG_TAG "InputEventReceiver"

#include <native_input_event_receiver/receiver.h>

#include <native_framework_input_channel/channel.h>
#include <native_handler/runtime.h>

#include <android-base/stringprintf.h>
#include <input/Input.h>
#include <input/InputTransport.h>
#include <log/log.h>
#include <utils/Errors.h>
#include <utils/Looper.h>

#include <algorithm>
#include <cmath>
#include <deque>
#include <limits>
#include <memory>
#include <mutex>
#include <new>
#include <utility>
#include <variant>
#include <cstring>

namespace {

constexpr char kReceiverReference = 0;

class Receiver final : public android::LooperCallback {
public:
    Receiver(const std::shared_ptr<android::InputChannel>& channel, const void* ownedQueue,
             android::sp<android::Looper> looper, const NativeInputReceiverCallbacks& callbacks)
          : mConsumer(channel), mQueue(ownedQueue), mLooper(std::move(looper)),
            mContext(callbacks.context), mCallbacks(callbacks) {}

    ~Receiver() override {
        dispose();
        mCallbacks.release_context(mContext);
        native_handler_runtime_queue_release(mQueue);
    }

    void initialize() { setFdEvents(ALOOPER_EVENT_INPUT); }

    void dispose() {
        // InputEventReceiver mirrors the original native dispose: an
        // already-active consume frame can subsequently acknowledge focus or
        // other control events and call setFdEvents again. Its Java-side
        // pointer guard lives in the Rust receiver, not a sticky C++ flag.
        setFdEvents(0);
    }

    int handleEvent(int, int events, void*) override {
        // Looper may release its callback reference when this returns. Keep the receiver,
        // its InputConsumer and callback capability alive throughout the dispatch frame.
        android::sp<Receiver> self(this);
        if (events & (ALOOPER_EVENT_ERROR | ALOOPER_EVENT_HANGUP)) return 0;

        void* failure = nullptr;
        android::status_t status = android::OK;
        if (events & ALOOPER_EVENT_INPUT) {
            status = consumeOriginal(false, -1, nullptr, &failure);
        } else if (events & ALOOPER_EVENT_OUTPUT) {
            status = processOutbound();
        } else {
            ALOGW("channel '%s' ~ Spurious poll callback: 0x%x",
                  mConsumer.getChannel()->getName().c_str(), events);
        }
        if (failure != nullptr) {
            // The Runtime queues the original owner failure for the Looper poll boundary;
            // no Rust error or C++ exception unwinds through a native callback.
            native_handler_runtime_raise_native_callback_failure(
                    mQueue, failure, "handleReceiveCallback");
        }
        if (events & ALOOPER_EVENT_INPUT) {
            return status == android::OK || status == android::NO_MEMORY ? 1 : 0;
        }
        if (events & ALOOPER_EVENT_OUTPUT) {
            return status == android::OK || status == android::WOULD_BLOCK ? 1 : 0;
        }
        return 1; // Original spurious callback keeps the fd registration.
    }

    android::status_t finishOriginal(uint32_t seq, bool handled) {
        mOutbound.push_back(Finish{seq, handled});
        return processOutbound();
    }

    android::status_t consumeOriginal(bool batches, int64_t frameTime, bool* consumed,
                                      void** pendingFailure) {
        if (batches) mBatchedPending = false;
        if (consumed != nullptr) *consumed = false;
        // Same native local receiver reference, lazily acquired only when needed.
        struct ReceiverLease {
            const NativeInputReceiverCallbacks& callbacks;
            void* value = nullptr;
            ~ReceiverLease() {
                if (value != nullptr) callbacks.release_receiver(value);
            }
            void* acquire() {
                return value == nullptr
                        ? callbacks.acquire_receiver(callbacks.context, &value) : nullptr;
            }
        } receiver{mCallbacks};
        auto recordFailure = [&](void* failure) {
            if (failure == nullptr) return;
            // A newly thrown callback failure replaces the pending throwable;
            // an ordinary return does not clear an earlier callback failure.
            void* previous = std::exchange(*pendingFailure, failure);
            if (previous != nullptr) native_handler_runtime_failure_release(previous);
        };
        enum class Acquisition { Ready, Retired, Failed };
        auto acquireReceiver = [&]() {
            if (void* failure = receiver.acquire(); failure != nullptr) {
                recordFailure(failure);
                return Acquisition::Failed;
            }
            if (receiver.value != nullptr) return Acquisition::Ready;
            ALOGW("channel '%s' ~ Receiver object was finalized without being disposed.",
                  mConsumer.getChannel()->getName().c_str());
            return Acquisition::Retired;
        };
        bool skipCallbacks = false;
        for (;;) {
            uint32_t seq = 0;
            android::InputEvent* event = nullptr;
            android::status_t status = mConsumer.consume(&mFactory, batches, frameTime,
                                                         &seq, &event);
            if (status != android::OK && status != android::WOULD_BLOCK) {
                ALOGE("channel '%s' ~ Failed to consume input event.  status=%s(%d)",
                      mConsumer.getChannel()->getName().c_str(),
                      android::statusToString(status).c_str(), status);
                return status;
            }
            if (status == android::WOULD_BLOCK) {
                if (!skipCallbacks && !mBatchedPending && mConsumer.hasPendingBatch()) {
                    const auto acquired = acquireReceiver();
                    if (acquired == Acquisition::Retired) return android::DEAD_OBJECT;
                    if (acquired == Acquisition::Failed) return android::OK;
                    mBatchedPending = true;
                    recordFailure(mCallbacks.batch_pending(receiver.value,
                                                               mConsumer.getPendingBatchSource()));
                    if (*pendingFailure != nullptr) {
                        ALOGE("Exception dispatching batched input events.");
                        mBatchedPending = false;
                    }
                }
                return android::OK;
            }
            LOG_ALWAYS_FATAL_IF(event == nullptr, "InputConsumer returned a null event");
            if (skipCallbacks) continue;
            const auto acquired = acquireReceiver();
            if (acquired == Acquisition::Retired) return android::DEAD_OBJECT;
            if (acquired == Acquisition::Failed) {
                // The original pending-failure path drains this consume frame
                // without callbacks or acknowledgements, then raises that CF.
                skipCallbacks = true;
                continue;
            }
            switch (event->getType()) {
                case android::InputEventType::FOCUS:
                    recordFailure(mCallbacks.focus(receiver.value,
                            static_cast<android::FocusEvent*>(event)->getHasFocus()));
                    finishOriginal(seq, true);
                    continue;
                case android::InputEventType::CAPTURE:
                    recordFailure(mCallbacks.capture(receiver.value,
                            static_cast<android::CaptureEvent*>(event)->getPointerCaptureEnabled()));
                    finishOriginal(seq, true);
                    continue;
                case android::InputEventType::DRAG: {
                    const auto* drag = static_cast<android::DragEvent*>(event);
                    recordFailure(mCallbacks.drag(receiver.value, drag->isExiting(),
                                                       drag->getX(), drag->getY()));
                    finishOriginal(seq, true);
                    continue;
                }
                case android::InputEventType::TOUCH_MODE:
                    recordFailure(mCallbacks.touch_mode(receiver.value,
                            static_cast<android::TouchModeEvent*>(event)->isInTouchMode()));
                    finishOriginal(seq, true);
                    continue;
                case android::InputEventType::MOTION:
                    // Preserve the original bitwise test (not action-masked equality).
                    if (consumed != nullptr &&
                        (static_cast<android::MotionEvent*>(event)->getAction() &
                         AMOTION_EVENT_ACTION_MOVE)) *consumed = true;
                    break;
                case android::InputEventType::KEY:
                    break;
                default:
                    LOG_ALWAYS_FATAL("InputConsumer produced an unexpected input event type");
            }
            NativeInputReceivedResult result = mCallbacks.input_event(receiver.value, seq,
                    static_cast<int32_t>(event->getType()), event);
            recordFailure(result.failure);
            if (!result.event_obtained) {
                ALOGW("channel '%s' ~ Failed to obtain event object.",
                      mConsumer.getChannel()->getName().c_str());
                skipCallbacks = true;
            } else if (*pendingFailure != nullptr) {
                ALOGE("Exception dispatching input event.");
                skipCallbacks = true;
            }
        }
    }

    android::status_t reportTimeline(int32_t id, int64_t gpu, int64_t present) {
        std::array<nsecs_t, android::GraphicsTimeline::SIZE> timeline;
        timeline[android::GraphicsTimeline::GPU_COMPLETED_TIME] = gpu;
        timeline[android::GraphicsTimeline::PRESENT_TIME] = present;
        mOutbound.push_back(Timeline{id, timeline});
        return processOutbound();
    }

    void* exception(const std::string& message) {
        return mCallbacks.exception(mContext, message.c_str());
    }

private:
    struct Finish { uint32_t seq; bool handled; };
    struct Timeline {
        int32_t id;
        std::array<nsecs_t, android::GraphicsTimeline::SIZE> timeline;
    };

    void setFdEvents(int events) {
        std::lock_guard lock(mFdLock);
        if (mFdEvents == events) return;
        mFdEvents = events;
        const int fd = mConsumer.getChannel()->getFd();
        if (events != 0) mLooper->addFd(fd, 0, events, this, nullptr);
        else mLooper->removeFd(fd);
    }

    android::status_t processOutbound() {
        while (!mOutbound.empty()) {
            android::status_t status;
            if (const auto* finish = std::get_if<Finish>(&mOutbound.front())) {
                status = mConsumer.sendFinishedSignal(finish->seq, finish->handled);
            } else {
                const auto& timeline = std::get<Timeline>(mOutbound.front());
                status = mConsumer.sendTimeline(timeline.id, timeline.timeline);
            }
            if (status == android::OK) {
                mOutbound.pop_front();
                continue;
            }
            if (status == android::WOULD_BLOCK) {
                setFdEvents(ALOOPER_EVENT_INPUT | ALOOPER_EVENT_OUTPUT);
                return status;
            }
            ALOGW("Failed to send outbound event on channel '%s'.  status=%s(%d)",
                  mConsumer.getChannel()->getName().c_str(),
                  android::statusToString(status).c_str(), status);
            if (status != android::DEAD_OBJECT) {
                void* failure = exception(android::base::StringPrintf(
                        "Failed to send outbound event.  status=%s(%d)",
                        android::statusToString(status).c_str(), status));
                native_handler_runtime_raise_native_callback_failure(
                        mQueue, failure, "finishInputEvent");
            }
            return status;
        }
        setFdEvents(ALOOPER_EVENT_INPUT);
        return android::OK;
    }

    android::InputConsumer mConsumer;
    const void* mQueue;
    android::sp<android::Looper> mLooper;
    void* mContext;
    NativeInputReceiverCallbacks mCallbacks;
    android::PreallocatedInputEventFactory mFactory;
    std::deque<std::variant<Finish, Timeline>> mOutbound;
    std::mutex mFdLock;
    bool mBatchedPending = false;
    int mFdEvents = 0;
};

struct ChannelVisit { std::shared_ptr<android::InputChannel> channel; };
void visitChannel(void* context, const void* borrowedShared) {
    auto* visit = static_cast<ChannelVisit*>(context);
    visit->channel = *static_cast<const std::shared_ptr<android::InputChannel>*>(borrowedShared);
}

} // namespace

extern "C" void native_input_event_receiver_dispose(void* receiver) {
    if (receiver != nullptr) static_cast<Receiver*>(receiver)->dispose();
}

extern "C" void native_input_event_receiver_release(void* receiver) {
    if (receiver == nullptr) return;
    android::sp<Receiver> hold(static_cast<Receiver*>(receiver));
    hold->dispose();
    hold->decStrong(&kReceiverReference);
}

// ABI-INTEROP: nativeInit
extern "C" void* native_input_event_receiver_init(
        void* retainedChannel, const void* ownedQueue,
        const NativeInputReceiverCallbacks* callbacks, void** output) {
    // These are internal language-boundary invariants, not additional Android
    // argument failures or an alternative default receiver.
    LOG_ALWAYS_FATAL_IF(callbacks == nullptr || output == nullptr ||
            callbacks->acquire_receiver == nullptr || callbacks->release_receiver == nullptr ||
            callbacks->input_event == nullptr || callbacks->focus == nullptr ||
            callbacks->capture == nullptr || callbacks->drag == nullptr ||
            callbacks->touch_mode == nullptr || callbacks->batch_pending == nullptr ||
            callbacks->exception == nullptr || callbacks->release_context == nullptr,
            "Incomplete InputEventReceiver native callback contract");
    *output = nullptr;
    auto fail = [&](const char* message) {
        void* failure = callbacks->exception(callbacks->context, message);
        callbacks->release_context(callbacks->context);
        if (ownedQueue != nullptr) native_handler_runtime_queue_release(ownedQueue);
        return failure;
    };
    ChannelVisit channel;
    if (retainedChannel == nullptr ||
        !native_framework_input_channel_visit_retained(retainedChannel, &channel, visitChannel) ||
        channel.channel == nullptr) return fail("InputChannel is not initialized.");
    if (ownedQueue == nullptr) return fail("MessageQueue is not initialized.");
    void* nativeLooper = native_handler_runtime_acquire_platform_looper(ownedQueue);
    if (nativeLooper == nullptr) return fail("MessageQueue is not initialized.");
    android::sp<android::Looper> looper(static_cast<android::Looper*>(nativeLooper));
    native_handler_runtime_release_platform_looper(nativeLooper);
    auto receiver = android::sp<Receiver>::make(channel.channel, ownedQueue, std::move(looper),
                                                *callbacks);
    receiver->initialize(); // Original initialize sets the fd and returns OK.
    receiver->incStrong(&kReceiverReference);
    *output = receiver.get();
    return nullptr;
}

// ABI-INTEROP: nativeFinishInputEvent
extern "C" void* native_input_event_receiver_finish(void* raw, uint32_t seq, bool handled) {
    android::sp<Receiver> receiver(static_cast<Receiver*>(raw));
    android::status_t status = receiver->finishOriginal(seq, handled);
    if (status == android::OK || status == android::WOULD_BLOCK ||
        status == android::DEAD_OBJECT) return nullptr;
    return receiver->exception(android::base::StringPrintf(
            "Failed to finish input event.  status=%s(%d)",
            android::statusToString(status).c_str(), status));
}

// ABI-INTEROP: nativeConsumeBatchedInputEvents
extern "C" void* native_input_event_receiver_consume_batch(void* raw, int64_t frameTime,
                                                           bool* consumed) {
    android::sp<Receiver> receiver(static_cast<Receiver*>(raw));
    void* failure = nullptr;
    android::status_t status = receiver->consumeOriginal(true, frameTime, consumed, &failure);
    if (failure != nullptr) return failure; // The original callback exception wins.
    if (status != android::OK && status != android::DEAD_OBJECT) {
        *consumed = false;
        return receiver->exception(android::base::StringPrintf(
                "Failed to consume batched input event.  status=%s(%d)",
                android::statusToString(status).c_str(), status));
    }
    return nullptr;
}

// ABI-INTEROP: nativeReportTimeline
extern "C" void* native_input_event_receiver_report_timeline(void* raw, int32_t id,
                                                             int64_t gpu, int64_t present) {
    if (android::IdGenerator::getSource(id) != android::IdGenerator::Source::INPUT_READER) {
        return nullptr;
    }
    android::sp<Receiver> receiver(static_cast<Receiver*>(raw));
    android::status_t status = receiver->reportTimeline(id, gpu, present);
    if (status == android::OK || status == android::WOULD_BLOCK ||
        status == android::DEAD_OBJECT) return nullptr;
    return receiver->exception(android::base::StringPrintf(
            "Failed to send timeline.  status=%s(%d)", strerror(-status), status));
}

namespace {
const android::MotionEvent* asMotion(const void* borrowed) {
    return static_cast<const android::MotionEvent*>(borrowed);
}
bool validIndex(const android::MotionEvent* motion, int32_t index) {
    return motion != nullptr && index >= 0 && static_cast<size_t>(index) < motion->getPointerCount();
}
bool validHistory(const android::MotionEvent* motion, int32_t position) {
    return motion != nullptr && position >= 0 &&
            static_cast<size_t>(position) < motion->getHistorySize();
}
} // namespace

extern "C" int32_t native_input_motion_source(const void* motion) {
    return asMotion(motion)->getSource();
}
extern "C" int32_t native_input_motion_display_id(const void* motion) {
    return asMotion(motion)->getDisplayId();
}
// API: M:android.view.MotionEvent#getAction()
extern "C" int32_t native_input_motion_action(const void* motion) {
    return asMotion(motion)->getAction();
}
extern "C" int32_t native_input_motion_action_masked(const void* motion) {
    return asMotion(motion)->getActionMasked();
}
extern "C" int32_t native_input_motion_action_index(const void* motion) {
    return asMotion(motion)->getActionIndex();
}
extern "C" int32_t native_input_motion_classification(const void* motion) {
    return static_cast<int32_t>(asMotion(motion)->getClassification());
}
extern "C" int32_t native_input_motion_pointer_count(const void* motion) {
    return static_cast<int32_t>(std::min(asMotion(motion)->getPointerCount(),
                                         static_cast<size_t>(std::numeric_limits<int32_t>::max())));
}
extern "C" int32_t native_input_motion_pointer_id(const void* motion, int32_t index) {
    return validIndex(asMotion(motion), index) ? asMotion(motion)->getPointerId(index) : -1;
}
extern "C" int64_t native_input_motion_event_time_ns(const void* motion) {
    return asMotion(motion)->getEventTime();
}
extern "C" int32_t native_input_motion_history_size(const void* motion) {
    return static_cast<int32_t>(std::min(asMotion(motion)->getHistorySize(),
                                         static_cast<size_t>(std::numeric_limits<int32_t>::max())));
}
extern "C" int64_t native_input_motion_historical_event_time_ns(const void* motion,
                                                                    int32_t position) {
    return validHistory(asMotion(motion), position)
            ? asMotion(motion)->getHistoricalEventTime(position) : 0;
}
extern "C" float native_input_motion_historical_x(const void* motion, int32_t index,
                                                     int32_t position) {
    return validIndex(asMotion(motion), index) && validHistory(asMotion(motion), position)
            ? asMotion(motion)->getHistoricalX(index, position) : NAN;
}
extern "C" float native_input_motion_historical_y(const void* motion, int32_t index,
                                                     int32_t position) {
    return validIndex(asMotion(motion), index) && validHistory(asMotion(motion), position)
            ? asMotion(motion)->getHistoricalY(index, position) : NAN;
}
extern "C" bool native_input_motion_is_touch_event(const void* motion) {
    return asMotion(motion)->isTouchEvent();
}
extern "C" float native_input_motion_x(const void* motion, int32_t index) {
    return validIndex(asMotion(motion), index) ? asMotion(motion)->getX(index) : NAN;
}
extern "C" float native_input_motion_y(const void* motion, int32_t index) {
    return validIndex(asMotion(motion), index) ? asMotion(motion)->getY(index) : NAN;
}
extern "C" float native_input_motion_raw_x(const void* motion, int32_t index) {
    return validIndex(asMotion(motion), index) ? asMotion(motion)->getRawX(index) : NAN;
}
extern "C" float native_input_motion_raw_y(const void* motion, int32_t index) {
    return validIndex(asMotion(motion), index) ? asMotion(motion)->getRawY(index) : NAN;
}
extern "C" float native_input_motion_cursor_x(const void* motion) {
    return asMotion(motion)->getXCursorPosition();
}
extern "C" float native_input_motion_cursor_y(const void* motion) {
    return asMotion(motion)->getYCursorPosition();
}
