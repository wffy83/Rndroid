/*
 * Copyright 2026 The Android Open Source Project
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

#include "legacy_device_config_bridge.h"

#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IPCThreadState.h>
#include <binder/IResultReceiver.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <private/android_filesystem_config.h>
#include <utils/String16.h>
#include <utils/String8.h>
#include <utils/Vector.h>

#include <optional>
#include <utility>
#include <vector>

namespace {

using android::BBinder;
using android::IBinder;
using android::IPCThreadState;
using android::IResultReceiver;
using android::Parcel;
using android::sp;
using android::String16;
using android::String8;
using android::Vector;

class LegacyDeviceConfigBinder final : public BBinder {
public:
    explicit LegacyDeviceConfigBinder(NativeLegacyDeviceConfigCallbacks callbacks)
          : callbacks_(callbacks) {}

    ~LegacyDeviceConfigBinder() override {
        if (callbacks_.destroy_context != nullptr) {
            callbacks_.destroy_context(callbacks_.context);
        }
    }

    const String16& getInterfaceDescriptor() const override {
        static const String16 kEmptyDescriptor;
        return kEmptyDescriptor;
    }

protected:
    android::status_t onTransact(uint32_t code, const Parcel& data, Parcel* reply,
                                 uint32_t flags) override {
        if (code == IBinder::INTERFACE_TRANSACTION) {
            if (reply == nullptr) {
                return android::BAD_VALUE;
            }
            // `new Binder()` has a null descriptor. Preserve null rather than inventing AIDL.
            return reply->writeString16(std::nullopt);
        }
        if (code != IBinder::SHELL_COMMAND_TRANSACTION) {
            return BBinder::onTransact(code, data, reply, flags);
        }

        const int input = data.readFileDescriptor();
        const int output = data.readFileDescriptor();
        const int error = data.readFileDescriptor();
        const int32_t argument_count = data.readInt32();
        if (input == android::BAD_TYPE || output == android::BAD_TYPE ||
            error == android::BAD_TYPE || argument_count < 0) {
            return finishShell(nullptr, -1, reply, android::BAD_VALUE);
        }

        std::vector<String8> arguments;
        std::vector<const char*> argument_pointers;
        arguments.reserve(static_cast<size_t>(argument_count));
        argument_pointers.reserve(static_cast<size_t>(argument_count));
        for (int32_t index = 0; index < argument_count && data.dataAvail() > 0; ++index) {
            arguments.emplace_back(data.readString16());
        }
        for (const String8& argument : arguments) {
            argument_pointers.push_back(argument.c_str());
        }

        data.readStrongBinder(); // ShellCallback is unused by DeviceConfigService.
        sp<IResultReceiver> result_receiver = IResultReceiver::asInterface(data.readStrongBinder());
        const uid_t calling_uid = IPCThreadState::self()->getCallingUid();
        if (calling_uid != AID_ROOT && calling_uid != AID_SHELL) {
            if (result_receiver != nullptr) {
                result_receiver->send(-1);
            }
            if (reply == nullptr) {
                return android::PERMISSION_DENIED;
            }
            return android::binder::Status::
                    fromExceptionCode(android::binder::Status::EX_SECURITY,
                                      "Shell commands are only callable by ADB")
                            .writeToParcel(reply);
        }

        int32_t result = -1;
        if (callbacks_.shell_command != nullptr) {
            result = callbacks_.shell_command(callbacks_.context, input, output, error,
                                              argument_pointers.data(), argument_pointers.size());
        }
        // ShellCommand returns its logical result through ResultReceiver. The Binder transaction
        // itself succeeds even for command result -1, unlike NDK's generic shell callback.
        return finishShell(result_receiver, result, reply, android::OK);
    }

private:
    static android::status_t finishShell(const sp<IResultReceiver>& receiver, int32_t result,
                                         Parcel* reply, android::status_t transaction_status) {
        if (receiver != nullptr) {
            receiver->send(result);
        }
        if (reply != nullptr && transaction_status == android::OK) {
            const android::status_t status = reply->writeNoException();
            if (status != android::OK) {
                return status;
            }
        }
        return transaction_status;
    }

    const NativeLegacyDeviceConfigCallbacks callbacks_;
};

struct LegacyDeviceConfigHandle {
    sp<LegacyDeviceConfigBinder> binder;
};

} // namespace

extern "C" void* native_settings_provider_legacy_device_config_create(
        const NativeLegacyDeviceConfigCallbacks* callbacks) {
    if (callbacks == nullptr || callbacks->context == nullptr ||
        callbacks->destroy_context == nullptr || callbacks->shell_command == nullptr) {
        return nullptr;
    }
    auto* handle = new LegacyDeviceConfigHandle;
    handle->binder = sp<LegacyDeviceConfigBinder>::make(*callbacks);
    return handle;
}

extern "C" void native_settings_provider_legacy_device_config_destroy(void* service) {
    delete static_cast<LegacyDeviceConfigHandle*>(service);
}

extern "C" void* native_settings_provider_legacy_device_config_acquire_binder(void* service) {
    auto* handle = static_cast<LegacyDeviceConfigHandle*>(service);
    if (handle == nullptr || handle->binder == nullptr) {
        return nullptr;
    }
    return AIBinder_fromPlatformBinder(handle->binder);
}
