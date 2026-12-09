// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "NativeAppOpsLegacy"

#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IBinder.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <native_appops/legacy_bridge.h>
#include <utils/Errors.h>
#include <utils/String16.h>
#include <utils/String8.h>

#include <optional>

namespace android {
namespace {

constexpr uint32_t kCheckOperation = IBinder::FIRST_CALL_TRANSACTION;
constexpr uint32_t kNoteOperation = IBinder::FIRST_CALL_TRANSACTION + 1;
constexpr uint32_t kStartOperation = IBinder::FIRST_CALL_TRANSACTION + 2;
constexpr uint32_t kFinishOperation = IBinder::FIRST_CALL_TRANSACTION + 3;
constexpr uint32_t kStartWatchingMode = IBinder::FIRST_CALL_TRANSACTION + 4;
constexpr uint32_t kStopWatchingMode = IBinder::FIRST_CALL_TRANSACTION + 5;
constexpr uint32_t kPermissionToOpCode = IBinder::FIRST_CALL_TRANSACTION + 6;
constexpr uint32_t kCheckAudioOperation = IBinder::FIRST_CALL_TRANSACTION + 7;
constexpr uint32_t kShouldCollectNotes = IBinder::FIRST_CALL_TRANSACTION + 8;
constexpr uint32_t kSetCameraAudioRestriction = IBinder::FIRST_CALL_TRANSACTION + 9;
constexpr uint32_t kStartWatchingModeWithFlags = IBinder::FIRST_CALL_TRANSACTION + 10;
// The API-34 native IAppOpsService client prefix ends at +10; retain its complete wire surface.

const String16& legacyDescriptor() {
    static const String16 descriptor("com.android.internal.app.IAppOpsService");
    return descriptor;
}

const String16& callbackDescriptor() {
    static const String16 descriptor("com.android.internal.app.IAppOpsCallback");
    return descriptor;
}

class OwnedNdkBinder final {
public:
    explicit OwnedNdkBinder(const sp<IBinder>& binder)
          : mBinder(AIBinder_fromPlatformBinder(binder)) {}

    ~OwnedNdkBinder() {
        if (mBinder != nullptr) {
            AIBinder_decStrong(mBinder);
        }
    }

    AIBinder* release() {
        AIBinder* binder = mBinder;
        mBinder = nullptr;
        return binder;
    }

private:
    AIBinder* mBinder;
};

status_t writeStatus(Parcel* reply, NativeAppOpsLegacyStatus status) {
    if (reply == nullptr) {
        native_appops_legacy_status_message_destroy(status.message);
        return BAD_VALUE;
    }
    status_t result;
    if (status.exception_code == 0) {
        result = reply->writeNoException();
    } else {
        const char* message = status.message != nullptr ? status.message : "Native AppOps failure";
        result = binder::Status::fromExceptionCode(status.exception_code, String8(message))
                         .writeToParcel(reply);
    }
    native_appops_legacy_status_message_destroy(status.message);
    return result;
}

status_t writeIntResult(Parcel* reply, NativeAppOpsLegacyIntResult result) {
    status_t status = writeStatus(reply, result.status);
    if (status != OK || result.status.exception_code != 0) {
        return status;
    }
    return reply->writeInt32(result.value);
}

status_t writeSyncNotedResult(Parcel* reply, NativeAppOpsLegacyIntResult result, int32_t code,
                              const std::optional<String16>& attributionTag,
                              const String16& packageName) {
    status_t status = writeStatus(reply, result.status);
    if (status != OK || result.status.exception_code != 0) {
        return status;
    }
    uint8_t parcelFlags = 0;
    if (attributionTag.has_value()) parcelFlags |= 0x4;
    parcelFlags |= 0x8;
    if ((status = reply->writeInt32(1)) != OK ||
        (status = reply->writeByte(static_cast<int8_t>(parcelFlags))) != OK ||
        (status = reply->writeInt32(result.value)) != OK ||
        (status = reply->writeInt32(code)) != OK) {
        return status;
    }
    if (attributionTag.has_value() &&
        (status = reply->writeString16(attributionTag.value())) != OK) {
        return status;
    }
    return reply->writeString16(packageName);
}

bool validInput(const Parcel& data) {
    return data.errorCheck() == OK;
}

class LegacyAppOpsBinder final : public BBinder {
public:
    LegacyAppOpsBinder(void* context, const sp<IBinder>& extension) : mContext(context) {
        setExtension(extension);
    }

    ~LegacyAppOpsBinder() override { native_appops_legacy_context_destroy(mContext); }

    const String16& getInterfaceDescriptor() const override { return legacyDescriptor(); }

protected:
    status_t onTransact(uint32_t transactionCode, const Parcel& data, Parcel* reply,
                        uint32_t flags) override {
        if (transactionCode >= IBinder::FIRST_CALL_TRANSACTION &&
            transactionCode <= IBinder::LAST_CALL_TRANSACTION) {
            if (transactionCode > kStartWatchingModeWithFlags) {
                return UNKNOWN_TRANSACTION;
            }
            if (!data.checkInterface(this)) {
                return PERMISSION_DENIED;
            }
        }

        switch (transactionCode) {
            case kCheckOperation: {
                const int32_t code = data.readInt32();
                const int32_t uid = data.readInt32();
                const String16 packageName = data.readString16();
                if (!validInput(data)) return BAD_VALUE;
                return writeIntResult(reply,
                                      native_appops_legacy_check_operation(mContext, code, uid,
                                                                           packageName.string(),
                                                                           packageName.size()));
            }
            case kNoteOperation: {
                const int32_t code = data.readInt32();
                const int32_t uid = data.readInt32();
                const String16 packageName = data.readString16();
                std::optional<String16> attributionTag;
                if (data.readString16(&attributionTag) != OK) return BAD_VALUE;
                const bool collectAsync = data.readBool();
                const String16 message = data.readString16();
                const bool collectMessage = data.readBool();
                if (!validInput(data)) return BAD_VALUE;
                const char16_t* tag = attributionTag ? attributionTag->string() : nullptr;
                const size_t tagLength = attributionTag ? attributionTag->size() : 0;
                return writeSyncNotedResult(reply,
                                            native_appops_legacy_note_operation(
                                                    mContext, code, uid, packageName.string(),
                                                    packageName.size(), tag, tagLength,
                                                    attributionTag.has_value(), collectAsync,
                                                    message.string(), message.size(),
                                                    collectMessage),
                                            code, attributionTag, packageName);
            }
            case kStartOperation: {
                sp<IBinder> token;
                if (data.readStrongBinder(&token) != OK || token == nullptr) return BAD_VALUE;
                const int32_t code = data.readInt32();
                const int32_t uid = data.readInt32();
                const String16 packageName = data.readString16();
                std::optional<String16> attributionTag;
                if (data.readString16(&attributionTag) != OK) return BAD_VALUE;
                const bool startIfDefault = data.readBool();
                const bool collectAsync = data.readBool();
                std::optional<String16> message;
                if (data.readString16(&message) != OK) return BAD_VALUE;
                const bool collectMessage = data.readBool();
                if (!validInput(data)) return BAD_VALUE;
                OwnedNdkBinder tokenBinder(token);
                const char16_t* tag = attributionTag ? attributionTag->string() : nullptr;
                const size_t tagLength = attributionTag ? attributionTag->size() : 0;
                return writeSyncNotedResult(reply,
                                            native_appops_legacy_start_operation(
                                                    mContext, tokenBinder.release(), code, uid,
                                                    packageName.string(), packageName.size(), tag,
                                                    tagLength, attributionTag.has_value(),
                                                    startIfDefault, collectAsync,
                                                    message ? message->string() : nullptr,
                                                    message ? message->size() : 0,
                                                    message.has_value(), collectMessage),
                                            code, attributionTag, packageName);
            }
            case kFinishOperation: {
                sp<IBinder> token;
                if (data.readStrongBinder(&token) != OK || token == nullptr) return BAD_VALUE;
                const int32_t code = data.readInt32();
                const int32_t uid = data.readInt32();
                const String16 packageName = data.readString16();
                std::optional<String16> attributionTag;
                if (data.readString16(&attributionTag) != OK || !validInput(data)) return BAD_VALUE;
                OwnedNdkBinder tokenBinder(token);
                const char16_t* tag = attributionTag ? attributionTag->string() : nullptr;
                const size_t tagLength = attributionTag ? attributionTag->size() : 0;
                return writeStatus(reply,
                                   native_appops_legacy_finish_operation(mContext,
                                                                         tokenBinder.release(),
                                                                         code, uid,
                                                                         packageName.string(),
                                                                         packageName.size(), tag,
                                                                         tagLength,
                                                                         attributionTag
                                                                                 .has_value()));
            }
            case kStartWatchingMode: {
                const int32_t op = data.readInt32();
                std::optional<String16> packageName;
                if (data.readString16(&packageName) != OK) return BAD_VALUE;
                sp<IBinder> callback;
                if (data.readStrongBinder(&callback) != OK || !validInput(data)) {
                    return BAD_VALUE;
                }
                // AppOpsService validates `op` before treating a null callback as a no-op.
                if (callback == nullptr) {
                    return writeStatus(reply,
                                       native_appops_legacy_start_watching_mode(
                                               mContext, op,
                                               packageName ? packageName->string() : nullptr,
                                               packageName ? packageName->size() : 0,
                                               packageName.has_value(), 0, nullptr));
                }
                OwnedNdkBinder callbackBinder(callback);
                return writeStatus(reply,
                                   native_appops_legacy_start_watching_mode(mContext, op,
                                                                            packageName
                                                                                    ? packageName->string()
                                                                                    : nullptr,
                                                                            packageName
                                                                                    ? packageName->size()
                                                                                    : 0,
                                                                            packageName.has_value(),
                                                                            0,
                                                                            callbackBinder
                                                                                    .release()));
            }
            case kStopWatchingMode: {
                sp<IBinder> callback;
                if (data.readStrongBinder(&callback) != OK || !validInput(data)) {
                    return BAD_VALUE;
                }
                // AppOpsService.stopWatchingMode also treats null as a successful no-op.
                if (callback == nullptr) return reply->writeNoException();
                OwnedNdkBinder callbackBinder(callback);
                return writeStatus(reply,
                                   native_appops_legacy_stop_watching_mode(mContext,
                                                                           callbackBinder
                                                                                   .release()));
            }
            case kPermissionToOpCode: {
                const String16 permission = data.readString16();
                if (!validInput(data)) return BAD_VALUE;
                return writeIntResult(reply,
                                      native_appops_legacy_permission_to_op_code(mContext,
                                                                                 permission
                                                                                         .string(),
                                                                                 permission
                                                                                         .size()));
            }
            case kCheckAudioOperation: {
                const int32_t code = data.readInt32();
                const int32_t usage = data.readInt32();
                const int32_t uid = data.readInt32();
                const String16 packageName = data.readString16();
                if (!validInput(data)) return BAD_VALUE;
                return writeIntResult(reply,
                                      native_appops_legacy_check_audio_operation(mContext, code,
                                                                                 usage, uid,
                                                                                 packageName
                                                                                         .string(),
                                                                                 packageName
                                                                                         .size()));
            }
            case kShouldCollectNotes: {
                const int32_t opCode = data.readInt32();
                if (!validInput(data)) return BAD_VALUE;
                NativeAppOpsLegacyIntResult result =
                        native_appops_legacy_should_collect_notes(mContext, opCode);
                status_t status = writeStatus(reply, result.status);
                if (status != OK || result.status.exception_code != 0) return status;
                return reply->writeBool(result.value != 0);
            }
            case kSetCameraAudioRestriction: {
                const int32_t mode = data.readInt32();
                if (!validInput(data)) return BAD_VALUE;
                return writeStatus(reply,
                                   native_appops_legacy_set_camera_audio_restriction(mContext,
                                                                                     mode));
            }
            case kStartWatchingModeWithFlags: {
                const int32_t op = data.readInt32();
                std::optional<String16> packageName;
                if (data.readString16(&packageName) != OK) return BAD_VALUE;
                const int32_t watcherFlags = data.readInt32();
                sp<IBinder> callback;
                if (data.readStrongBinder(&callback) != OK || !validInput(data)) {
                    return BAD_VALUE;
                }
                // AppOpsService validates `op` before treating a null callback as a no-op.
                if (callback == nullptr) {
                    return writeStatus(reply,
                                       native_appops_legacy_start_watching_mode(
                                               mContext, op,
                                               packageName ? packageName->string() : nullptr,
                                               packageName ? packageName->size() : 0,
                                               packageName.has_value(), watcherFlags, nullptr));
                }
                OwnedNdkBinder callbackBinder(callback);
                return writeStatus(reply,
                                   native_appops_legacy_start_watching_mode(
                                           mContext, op,
                                           packageName ? packageName->string() : nullptr,
                                           packageName ? packageName->size() : 0,
                                           packageName.has_value(), watcherFlags,
                                           callbackBinder.release()));
            }
            default:
                return BBinder::onTransact(transactionCode, data, reply, flags);
        }
    }

private:
    void* const mContext;
};

} // namespace
} // namespace android

extern "C" AIBinder* native_appops_legacy_binder_create(void* context, AIBinder* typed_extension) {
    if (context == nullptr || typed_extension == nullptr) return nullptr;
    android::sp<android::IBinder> extension = AIBinder_toPlatformBinder(typed_extension);
    if (extension == nullptr) return nullptr;
    android::sp<android::LegacyAppOpsBinder> service =
            android::sp<android::LegacyAppOpsBinder>::make(context, extension);
    return AIBinder_fromPlatformBinder(service);
}

extern "C" int32_t native_appops_legacy_callback_op_changed(AIBinder* callback, int32_t op,
                                                            int32_t uid,
                                                            const char16_t* package_name,
                                                            size_t package_name_length) {
    if (callback == nullptr || (package_name == nullptr && package_name_length != 0)) {
        return android::BAD_VALUE;
    }
    android::sp<android::IBinder> binder = AIBinder_toPlatformBinder(callback);
    if (binder == nullptr) return android::DEAD_OBJECT;
    android::Parcel data;
    android::Parcel reply;
    android::status_t status = data.writeInterfaceToken(android::callbackDescriptor());
    if (status == android::OK) status = data.writeInt32(op);
    if (status == android::OK) status = data.writeInt32(uid);
    if (status == android::OK) {
        status = data.writeString16(package_name, package_name_length);
    }
    if (status != android::OK) return status;
    return binder->transact(android::IBinder::FIRST_CALL_TRANSACTION, data, &reply,
                            android::IBinder::FLAG_ONEWAY);
}
