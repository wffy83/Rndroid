// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "NativeRuntimeInitCrash"

#include <android/binder_libbinder.h>
#include <binder/IBinder.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <utils/Errors.h>
#include <utils/String16.h>
#include <utils/String8.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <new>
#include <optional>
#include <string>

// This is intentionally the one API-34 client transaction that Rust AIDL cannot express.  It
// matches IActivityManager.Proxy.handleApplicationCrash's synchronous wire exactly: interface
// token, nullable strong app Binder, Parcelable presence word, and CrashInfo's nine fields.

struct NativeRuntimeInitManagedCrashString {
    const char16_t* chars;
    size_t length;
    uint8_t present;
};

struct NativeRuntimeInitManagedCrashInfo {
    NativeRuntimeInitManagedCrashString exception_handler_class_name;
    NativeRuntimeInitManagedCrashString exception_class_name;
    NativeRuntimeInitManagedCrashString exception_message;
    NativeRuntimeInitManagedCrashString throw_file_name;
    NativeRuntimeInitManagedCrashString throw_class_name;
    NativeRuntimeInitManagedCrashString throw_method_name;
    int32_t throw_line_number;
    NativeRuntimeInitManagedCrashString stack_trace;
    NativeRuntimeInitManagedCrashString crash_tag;
};

struct NativeRuntimeInitManagedCrashResult {
    int32_t transport_status;
    int32_t exception_code;
    int32_t service_specific_error;
    uint8_t dead_object;
    uint8_t* message;
    size_t message_length;
};

namespace android {
namespace {

constexpr uint32_t kHandleApplicationCrash = IBinder::FIRST_CALL_TRANSACTION + 12;

const String16& activityManagerDescriptor() {
    static const String16 descriptor("android.app.IActivityManager");
    return descriptor;
}

static_assert(sizeof(char16_t) == sizeof(uint16_t));

std::string string8Bytes(const String8& value) {
    if (value.size() == 0) return {};
    return {value.string(), value.size()};
}

NativeRuntimeInitManagedCrashResult result(int32_t transport_status, int32_t exception_code,
                                           int32_t service_specific_error, bool dead_object,
                                           const std::string& message) {
    uint8_t* message_bytes = nullptr;
    size_t message_length = 0;
    if (!message.empty()) {
        message_bytes = new (std::nothrow) uint8_t[message.size()];
        if (message_bytes != nullptr) {
            std::memcpy(message_bytes, message.data(), message.size());
            message_length = message.size();
        }
    }
    return {transport_status,       exception_code,
            service_specific_error, static_cast<uint8_t>(dead_object ? 1 : 0),
            message_bytes,          message_length};
}

NativeRuntimeInitManagedCrashResult transportFailure(status_t status) {
    return result(status, binder::Status::EX_NONE, 0, status == DEAD_OBJECT,
                  std::to_string(status));
}

NativeRuntimeInitManagedCrashResult remoteFailure(const binder::Status& status) {
    return result(OK, status.exceptionCode(), status.serviceSpecificErrorCode(), false,
                  string8Bytes(status.toString8()));
}

status_t decodeString(const NativeRuntimeInitManagedCrashString& wire,
                      std::optional<String16>* value) {
    if (wire.present == 0) {
        if (wire.chars != nullptr || wire.length != 0) return BAD_VALUE;
        value->reset();
        return OK;
    }
    if (wire.present != 1 || (wire.chars == nullptr && wire.length != 0)) return BAD_VALUE;
    *value = String16(wire.chars, wire.length);
    return OK;
}

status_t writeNullableString(Parcel* data, const NativeRuntimeInitManagedCrashString& wire) {
    std::optional<String16> value;
    const status_t status = decodeString(wire, &value);
    if (status != OK) return status;
    return data->writeString16(value);
}

status_t writeCrashInfo(Parcel* data, const NativeRuntimeInitManagedCrashInfo& crash_info) {
    status_t status = data->writeInt32(1);
    if (status == OK) {
        status = writeNullableString(data, crash_info.exception_handler_class_name);
    }
    if (status == OK) status = writeNullableString(data, crash_info.exception_class_name);
    if (status == OK) status = writeNullableString(data, crash_info.exception_message);
    if (status == OK) status = writeNullableString(data, crash_info.throw_file_name);
    if (status == OK) status = writeNullableString(data, crash_info.throw_class_name);
    if (status == OK) status = writeNullableString(data, crash_info.throw_method_name);
    if (status == OK) status = data->writeInt32(crash_info.throw_line_number);
    if (status == OK) status = writeNullableString(data, crash_info.stack_trace);
    if (status == OK) status = writeNullableString(data, crash_info.crash_tag);
    return status;
}

} // namespace
} // namespace android

extern "C" NativeRuntimeInitManagedCrashResult native_runtimeinit_handle_application_crash(
        AIBinder* activity, AIBinder* application_object,
        const NativeRuntimeInitManagedCrashInfo* crash_info) {
    if (activity == nullptr) return android::transportFailure(android::BAD_VALUE);

    const android::sp<android::IBinder> activity_binder = AIBinder_toPlatformBinder(activity);
    if (activity_binder == nullptr) return android::transportFailure(android::DEAD_OBJECT);

    android::sp<android::IBinder> application_binder;
    if (application_object != nullptr) {
        application_binder = AIBinder_toPlatformBinder(application_object);
        if (application_binder == nullptr) return android::transportFailure(android::DEAD_OBJECT);
    }

    android::Parcel data;
    android::Parcel reply;
    android::status_t status = data.writeInterfaceToken(android::activityManagerDescriptor());
    if (status == android::OK) status = data.writeStrongBinder(application_binder);
    if (status == android::OK) {
        status = crash_info == nullptr ? data.writeInt32(0)
                                       : android::writeCrashInfo(&data, *crash_info);
    }
    if (status != android::OK) return android::transportFailure(status);

    // No FLAG_ONEWAY and no identity manipulation: this is the direct synchronous RuntimeInit
    // client call, and any current Binder caller identity stays intact for ActivityManager.
    status = activity_binder->transact(android::kHandleApplicationCrash, data, &reply, 0);
    if (status != android::OK) return android::transportFailure(status);

    android::binder::Status remote_status;
    status = remote_status.readFromParcel(reply);
    if (status != android::OK) return android::transportFailure(status);
    if (!remote_status.isOk()) return android::remoteFailure(remote_status);
    return android::result(android::OK, android::binder::Status::EX_NONE, 0, false, {});
}

extern "C" void native_runtimeinit_managed_crash_result_message_destroy(uint8_t* message) {
    delete[] message;
}
