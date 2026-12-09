/*
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#define LOG_TAG "InputEventSender"

#include <native_framework_input_channel/channel.h>
#include <native_handler/runtime.h>

#include <input/Input.h>
#include <input/InputTransport.h>
#include <log/log.h>
#include <utils/Looper.h>

#include <cinttypes>
#include <memory>
#include <optional>
#include <unordered_map>
#include <utility>
#include <variant>

namespace {
using android::InputPublisher;
using android::OK;
using android::status_t;

struct Callbacks {
    void* context;
    void* (*acquire)(void* context);
    void (*release)(void* caller);
    void* (*finished)(void* caller, uint32_t sequence, bool handled);
    void (*release_context)(void* context);
};

constexpr char kSenderReference = 0;

// NativeInputEventSender's scheduling and protocol remain on the supplied platform Looper.
// Only the receiver/callback ownership crosses the replacement language boundary.
class Sender final : public android::LooperCallback {
public:
    Sender(const std::shared_ptr<android::InputChannel>& channel, const void* queue,
           android::sp<android::Looper> looper, const Callbacks& callbacks)
          : mPublisher(channel), mQueue(queue), mLooper(std::move(looper)), mCallbacks(callbacks) {}

    ~Sender() override {
        mCallbacks.release_context(mCallbacks.context);
        native_handler_runtime_queue_release(mQueue);
    }

    void initialize() {
        mLooper->addFd(mPublisher.getChannel()->getFd(), 0, ALOOPER_EVENT_INPUT, this, nullptr);
    }

    void dispose() { mLooper->removeFd(mPublisher.getChannel()->getFd()); }

    status_t sendKeyEvent(uint32_t sequence, const android::KeyEvent& event) {
        const uint32_t published = mNextPublishedSeq++;
        const status_t status = mPublisher.publishKeyEvent(published, event.getId(), event.getDeviceId(),
                event.getSource(), event.getDisplayId(), event.getHmac(), event.getAction(),
                event.getFlags(), event.getKeyCode(), event.getScanCode(), event.getMetaState(),
                event.getRepeatCount(), event.getDownTime(), event.getEventTime());
        if (status != OK) {
            ALOGW("Failed to send key event on channel '%s': %d",
                    mPublisher.getChannel()->getName().c_str(), status);
            return status;
        }
        mPublished.emplace(published, sequence);
        return OK;
    }

    status_t sendMotionEvent(uint32_t sequence, const android::MotionEvent& event) {
        const size_t history = event.getHistorySize();
        for (size_t index = 0; index <= history; ++index) {
            const uint32_t published = mNextPublishedSeq++;
            const status_t status = mPublisher.publishMotionEvent(published, event.getId(),
                    event.getDeviceId(), event.getSource(), event.getDisplayId(), event.getHmac(),
                    event.getAction(), event.getActionButton(), event.getFlags(), event.getEdgeFlags(),
                    event.getMetaState(), event.getButtonState(), event.getClassification(),
                    event.getTransform(), event.getXPrecision(), event.getYPrecision(),
                    event.getRawXCursorPosition(), event.getRawYCursorPosition(), event.getRawTransform(),
                    event.getDownTime(), event.getHistoricalEventTime(index), event.getPointerCount(),
                    event.getPointerProperties(), event.getHistoricalRawPointerCoords(0, index));
            if (status != OK) {
                ALOGW("Failed to send motion event sample on channel '%s': %d",
                        mPublisher.getChannel()->getName().c_str(), status);
                return status;
            }
            // Only the final publication completes the original MotionEvent.
            mPublished.emplace(published, index == history ? std::optional(sequence) : std::nullopt);
        }
        return OK;
    }

private:
    int handleEvent(int, int events, void*) override {
        android::sp<Sender> self(this);
        if (events & (ALOOPER_EVENT_ERROR | ALOOPER_EVENT_HANGUP)) return 0;
        if (!(events & ALOOPER_EVENT_INPUT)) {
            ALOGW("Spurious input sender poll event: 0x%x", events);
            return 1;
        }
        auto caller = std::unique_ptr<void, decltype(mCallbacks.release)>(
                mCallbacks.acquire(mCallbacks.context), mCallbacks.release);
        if (!caller) return 0;
        void* failure = nullptr;
        const status_t result = receive(caller.get(), &failure);
        if (failure != nullptr) {
            native_handler_runtime_raise_native_callback_failure(mQueue, failure, "handleReceiveCallback");
        }
        return result == OK || result == android::NO_MEMORY ? 1 : 0;
    }

    status_t receive(void* caller, void** failure) {
        for (;;) {
            auto response = mPublisher.receiveConsumerResponse();
            if (!response.ok()) {
                const status_t status = response.error().code();
                if (status == android::WOULD_BLOCK) return OK;
                ALOGE("Failed to receive input response on channel '%s': %d",
                        mPublisher.getChannel()->getName().c_str(), status);
                return status;
            }
            // ImeInputEventSender inherits the original empty timeline callback.
            const auto* finished = std::get_if<InputPublisher::Finished>(&*response);
            if (finished == nullptr) continue;
            const auto found = mPublished.find(finished->seq);
            if (found == mPublished.end()) {
                ALOGW("Received finished signal for unknown seq number = %" PRIu32, finished->seq);
                continue;
            }
            const auto sequence = found->second;
            mPublished.erase(found);
            if (sequence && *failure == nullptr) {
                *failure = mCallbacks.finished(caller, *sequence, finished->handled);
            }
        }
    }

    InputPublisher mPublisher;
    const void* mQueue;
    android::sp<android::Looper> mLooper;
    const Callbacks mCallbacks;
    std::unordered_map<uint32_t, std::optional<uint32_t>> mPublished;
    uint32_t mNextPublishedSeq = 1;
};

void visitChannel(void* receiver, const void* shared) {
    *static_cast<std::shared_ptr<android::InputChannel>*>(receiver) =
            *static_cast<const std::shared_ptr<android::InputChannel>*>(shared);
}
} // namespace

// ABI-INTEROP: nativeInit
extern "C" void* native_ime_input_sender_create(void* channelHandle, const void* ownedQueue,
                                               const Callbacks* callbacks) {
    std::shared_ptr<android::InputChannel> channel;
    if (!native_framework_input_channel_visit_retained(channelHandle, &channel, visitChannel) || !channel) {
        callbacks->release_context(callbacks->context);
        native_handler_runtime_queue_release(ownedQueue);
        return nullptr;
    }
    void* rawLooper = native_handler_runtime_acquire_platform_looper(ownedQueue);
    if (rawLooper == nullptr) {
        callbacks->release_context(callbacks->context);
        native_handler_runtime_queue_release(ownedQueue);
        return nullptr;
    }
    android::sp<android::Looper> looper(static_cast<android::Looper*>(rawLooper));
    native_handler_runtime_release_platform_looper(rawLooper);
    auto sender = android::sp<Sender>::make(channel, ownedQueue, std::move(looper), *callbacks);
    sender->initialize();
    sender->incStrong(&kSenderReference);
    return sender.get();
}

// ABI-INTEROP: nativeDispose
extern "C" void native_ime_input_sender_dispose(void* value) {
    auto* sender = static_cast<Sender*>(value);
    sender->dispose();
    sender->decStrong(&kSenderReference);
}

// ABI-INTEROP: nativeSendKeyEvent
extern "C" int32_t native_ime_input_sender_send_key(void* value, uint32_t sequence, const void* event) {
    return static_cast<Sender*>(value)->sendKeyEvent(sequence, *static_cast<const android::KeyEvent*>(event));
}

// ABI-INTEROP: nativeSendMotionEvent
extern "C" int32_t native_ime_input_sender_send_motion(void* value, uint32_t sequence, const void* event) {
    return static_cast<Sender*>(value)->sendMotionEvent(sequence, *static_cast<const android::MotionEvent*>(event));
}
