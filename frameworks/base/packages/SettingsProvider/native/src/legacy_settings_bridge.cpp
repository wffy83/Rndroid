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

#include "legacy_settings_bridge.h"

#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IResultReceiver.h>
#include <binder/Parcel.h>
#include <utils/String16.h>
#include <utils/String8.h>
#include <utils/Vector.h>

#include <optional>
#include <vector>

namespace {

using android::BBinder;
using android::IBinder;
using android::IResultReceiver;
using android::Parcel;
using android::sp;
using android::String16;
using android::String8;
using android::Vector;

std::vector<String8> convertArguments(const Vector<String16>& arguments) {
    std::vector<String8> result;
    result.reserve(arguments.size());
    for (const String16& argument : arguments) {
        result.emplace_back(argument);
    }
    return result;
}

std::vector<const char*> argumentPointers(const std::vector<String8>& arguments) {
    std::vector<const char*> result;
    result.reserve(arguments.size());
    for (const String8& argument : arguments) {
        result.push_back(argument.c_str());
    }
    return result;
}

class LegacySettingsBinder final : public BBinder {
public:
    explicit LegacySettingsBinder(NativeLegacySettingsCallbacks callbacks)
          : callbacks_(callbacks) {}

    ~LegacySettingsBinder() override {
        if (callbacks_.destroy_context != nullptr) {
            callbacks_.destroy_context(callbacks_.context);
        }
    }

    const String16& getInterfaceDescriptor() const override {
        static const String16 kEmptyDescriptor;
        return kEmptyDescriptor;
    }

    android::status_t dump(int fd, const Vector<String16>& arguments) override {
        if (callbacks_.dump == nullptr) {
            return android::INVALID_OPERATION;
        }
        const std::vector<String8> converted = convertArguments(arguments);
        const std::vector<const char*> pointers = argumentPointers(converted);
        return callbacks_.dump(callbacks_.context, fd, pointers.data(), pointers.size()) == 0
                ? android::OK
                : android::UNKNOWN_ERROR;
    }

protected:
    android::status_t onTransact(uint32_t code, const Parcel& data, Parcel* reply,
                                 uint32_t flags) override {
        if (code == IBinder::INTERFACE_TRANSACTION) {
            if (reply == nullptr) {
                return android::BAD_VALUE;
            }
            return reply->writeString16(std::nullopt);
        }
        if (code != IBinder::SHELL_COMMAND_TRANSACTION) {
            return BBinder::onTransact(code, data, reply, flags);
        }

        const int input = data.readFileDescriptor();
        const int output = data.readFileDescriptor();
        const int error = data.readFileDescriptor();
        const int32_t argumentCount = data.readInt32();
        if (input == android::BAD_TYPE || output == android::BAD_TYPE ||
            error == android::BAD_TYPE || argumentCount < 0) {
            return finishShell(nullptr, -1, reply, android::BAD_VALUE);
        }

        Vector<String16> argumentVector;
        for (int32_t index = 0; index < argumentCount && data.dataAvail() > 0; ++index) {
            argumentVector.add(data.readString16());
        }
        const std::vector<String8> arguments = convertArguments(argumentVector);
        const std::vector<const char*> pointers = argumentPointers(arguments);
        data.readStrongBinder(); // ShellCallback is not consumed by SettingsService.
        sp<IResultReceiver> resultReceiver = IResultReceiver::asInterface(data.readStrongBinder());
        int32_t result = -1;
        if (callbacks_.shell_command != nullptr) {
            result = callbacks_.shell_command(callbacks_.context, input, output, error,
                                              pointers.data(), pointers.size());
        }
        return finishShell(resultReceiver, result, reply, android::OK);
    }

private:
    static android::status_t finishShell(const sp<IResultReceiver>& receiver, int32_t result,
                                         Parcel* reply, android::status_t transactionStatus) {
        if (receiver != nullptr) {
            receiver->send(result);
        }
        if (reply != nullptr && transactionStatus == android::OK) {
            const android::status_t status = reply->writeNoException();
            if (status != android::OK) {
                return status;
            }
        }
        return transactionStatus;
    }

    const NativeLegacySettingsCallbacks callbacks_;
};

struct LegacySettingsHandle {
    sp<LegacySettingsBinder> binder;
};

} // namespace

extern "C" void* native_settings_provider_legacy_settings_create(
        const NativeLegacySettingsCallbacks* callbacks) {
    if (callbacks == nullptr || callbacks->context == nullptr ||
        callbacks->destroy_context == nullptr || callbacks->shell_command == nullptr ||
        callbacks->dump == nullptr) {
        return nullptr;
    }
    auto* handle = new LegacySettingsHandle;
    handle->binder = sp<LegacySettingsBinder>::make(*callbacks);
    return handle;
}

extern "C" void native_settings_provider_legacy_settings_destroy(void* service) {
    delete static_cast<LegacySettingsHandle*>(service);
}

extern "C" void* native_settings_provider_legacy_settings_acquire_binder(void* service) {
    auto* handle = static_cast<LegacySettingsHandle*>(service);
    if (handle == nullptr || handle->binder == nullptr) {
        return nullptr;
    }
    return AIBinder_fromPlatformBinder(handle->binder);
}
