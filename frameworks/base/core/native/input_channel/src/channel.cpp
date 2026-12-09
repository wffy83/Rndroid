/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include <native_framework_input_channel/channel.h>

#include <android/binder_libbinder.h>
#include <android-base/stringprintf.h>
#include <binder/Parcel.h>
#include <input/InputTransport.h>
#include <utils/Errors.h>
#include <utils/Log.h>

#include <memory>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <utility>

namespace {

// InputChannel.java's NativeInputChannel has a shared_ptr which its receiver copies. The
// wrapper's data lock only protects the optional reference; releasing the last reference is
// deliberately outside the lock because fd close can wake the dispatcher and reenter callers.
class FrameworkInputChannel {
public:
    explicit FrameworkInputChannel(std::unique_ptr<android::InputChannel> channel,
                                   NativeInputChannelDisposeCallback dispose = nullptr,
                                   void* disposeData = nullptr)
          : mChannel(std::move(channel)), mDisposeCallback(dispose), mDisposeData(disposeData) {}

    std::shared_ptr<android::InputChannel> retain() const {
        std::lock_guard lock(mLock);
        return mChannel;
    }

    void dispose() {
        std::shared_ptr<android::InputChannel> current;
        NativeInputChannelDisposeCallback callback;
        void* data;
        {
            std::lock_guard lock(mLock);
            current = mChannel;
            callback = mDisposeCallback;
            data = mDisposeData;
        }
        if (!current) return;
        // Original NativeInputChannel::dispose calls its callback before clearing
        // that callback and mInputChannel. Do not enter Dispatcher under a field lock.
        if (callback) callback(data, &current);
        std::shared_ptr<android::InputChannel> previous;
        {
            std::lock_guard lock(mLock);
            mDisposeCallback = nullptr;
            mDisposeData = nullptr;
            previous.swap(mChannel);
        }
    }

private:
    mutable std::mutex mLock;
    std::shared_ptr<android::InputChannel> mChannel;
    NativeInputChannelDisposeCallback mDisposeCallback;
    void* mDisposeData;
};

using RetainedChannel = std::shared_ptr<android::InputChannel>;

} // namespace

extern "C" void* native_framework_input_channel_adopt(
        void* owned_channel, NativeInputChannelDisposeCallback dispose, void* dispose_data) {
    std::unique_ptr<android::InputChannel> channel(
            static_cast<android::InputChannel*>(owned_channel));
    if (!channel) return nullptr;
    return new FrameworkInputChannel(std::move(channel), dispose, dispose_data);
}

extern "C" void native_framework_input_channel_release(void* wrapper) {
    delete static_cast<FrameworkInputChannel*>(wrapper);
}

extern "C" void native_framework_input_channel_dispose(void* wrapper) {
    if (wrapper != nullptr) static_cast<FrameworkInputChannel*>(wrapper)->dispose();
}

// ABI-INTEROP: android_view_InputChannel_nativeOpenInputChannelPair
extern "C" NativeInputChannelPairResult native_framework_input_channel_open_pair(const char* name) {
    std::unique_ptr<android::InputChannel> server;
    std::unique_ptr<android::InputChannel> client;
    const android::status_t result = android::InputChannel::openInputChannelPair(name, server, client);
    if (result != android::OK) {
        const std::string message = android::base::StringPrintf(
                "Could not open input channel pair : %s", strerror(-result));
        char* error = ::strdup(message.c_str());
        LOG_ALWAYS_FATAL_IF(error == nullptr, "InputChannel native error allocation failed");
        return {nullptr, nullptr, error};
    }
    // These are the same NativeInputChannel-equivalent wrappers used by every
    // existing adopt/dup/Parcel receiver; libinput retains authority over FDs/token.
    auto serverWrapper = std::make_unique<FrameworkInputChannel>(std::move(server));
    auto clientWrapper = std::make_unique<FrameworkInputChannel>(std::move(client));
    return {serverWrapper.release(), clientWrapper.release(), nullptr};
}

// ABI-INTEROP: android_view_InputChannel_nativeDup
extern "C" NativeInputChannelDupResult native_framework_input_channel_dup(void* wrapper) {
    const auto failure = [](const char* message) -> NativeInputChannelDupResult {
        char* copy = ::strdup(message);
        LOG_ALWAYS_FATAL_IF(copy == nullptr, "InputChannel native error allocation failed");
        return {nullptr, copy};
    };
    if (wrapper == nullptr) {
        return failure("InputChannel has no valid NativeInputChannel");
    }
    auto channel = static_cast<FrameworkInputChannel*>(wrapper)->retain();
    if (!channel) {
        return failure("NativeInputChannel has no corresponding InputChannel");
    }
    auto duplicate = channel->dup();
    if (!duplicate) {
        return failure(android::base::StringPrintf("Could not duplicate input channel %s",
                                                 channel->getName().c_str()).c_str());
    }
    // InputChannel.dup copies the FD/connection token into an independent native
    // channel, but does not copy the server object's dispose callback.
    return {new FrameworkInputChannel(std::move(duplicate)), nullptr};
}

// ABI-INTEROP: android_view_InputChannel_nativeGetToken
extern "C" void* native_framework_input_channel_get_token(void* wrapper) {
    auto channel = wrapper == nullptr ? RetainedChannel{} :
            static_cast<FrameworkInputChannel*>(wrapper)->retain();
    if (!channel) return nullptr;
    return AIBinder_fromPlatformBinder(channel->getConnectionToken());
}

extern "C" void* native_framework_input_channel_retain(void* wrapper) {
    if (wrapper == nullptr) return nullptr;
    auto shared = static_cast<FrameworkInputChannel*>(wrapper)->retain();
    return shared ? new RetainedChannel(std::move(shared)) : nullptr;
}

extern "C" bool native_framework_input_channel_visit_retained(
        void* retained, void* context, NativeInputChannelSharedVisitor visitor) {
    if (retained == nullptr || visitor == nullptr) return false;
    visitor(context, retained);
    return true;
}

extern "C" void native_framework_input_channel_release_retained(void* retained) {
    delete static_cast<RetainedChannel*>(retained);
}

extern "C" void native_framework_input_channel_write_parcel(
        void* wrapper, void* borrowed_parcel, bool return_value) {
    android::Parcel* parcel = borrowed_parcel == nullptr ? nullptr :
            AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowed_parcel));
    if (parcel != nullptr) {
        auto channel = wrapper == nullptr ? RetainedChannel{} :
                static_cast<FrameworkInputChannel*>(wrapper)->retain();
        // API-34 JNI ignores both write statuses; Java's writeToParcel returns void.
        parcel->writeInt32(channel ? 1 : 0);
        if (channel) channel->writeToParcel(parcel);
    }
    // Java writeToParcel calls dispose after nativeWriteToParcel returns, including when its
    // underlying write failed. Keep the wrapper's lifetime independent of parcel.
    if (return_value && wrapper != nullptr) {
        static_cast<FrameworkInputChannel*>(wrapper)->dispose();
    }
}

extern "C" void* native_framework_input_channel_read_parcel(void* borrowed_parcel) {
    if (borrowed_parcel == nullptr) return nullptr;
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowed_parcel));
    if (parcel == nullptr) return nullptr;
    // The original JNI reads a bool via readInt32() and does not inspect parcel status.
    if (parcel->readInt32() == 0) return nullptr;
    auto channel = std::make_unique<android::InputChannel>();
    channel->readFromParcel(parcel); // API-34 JNI ignores this status as well.
    return new FrameworkInputChannel(std::move(channel));
}
