// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "NativeActivityManagerCrashIngress"

#include <string_view>
#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IBinder.h>
#include <binder/IPCThreadState.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <utils/Errors.h>
#include <utils/String16.h>
#include <utils/String8.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include "parcel_internal.h"
#include "native_framework_binder_dispatch/dispatch.h"

// The generated Rust Binder remains the
// authoritative implementation for API-34 IActivityManager transactions 1..12; this C++ BBinder
// forwards their original Parcels unchanged and only decodes transaction 13's unstructured Java
// Parcelable and the reached original memory-level/incoming-user queries. It does not create a second
// service, thread, registry, or state owner.

struct NativeActivityManagerManagedCrashString {
    const char16_t* chars;
    size_t length;
    uint8_t present;
};

struct NativeActivityManagerManagedCrashInfo {
    NativeActivityManagerManagedCrashString exception_handler_class_name;
    NativeActivityManagerManagedCrashString exception_class_name;
    NativeActivityManagerManagedCrashString exception_message;
    NativeActivityManagerManagedCrashString throw_file_name;
    NativeActivityManagerManagedCrashString throw_class_name;
    NativeActivityManagerManagedCrashString throw_method_name;
    int32_t throw_line_number;
    NativeActivityManagerManagedCrashString stack_trace;
    NativeActivityManagerManagedCrashString crash_tag;
};

struct NativeActivityManagerManagedCrashStatus {
    int32_t exception_code;
    char* message;
    void* original_failure;
};

extern "C" {
int32_t native_activity_manager_hang_receiver(const void* context, const AParcel* data,
        AParcel* reply, void* session, bool shell_command, bool valid_interface,
        bool has_reply, int32_t transaction);
int32_t native_activity_manager_ui_process_receiver(const void* context,
        const AParcel* data, AParcel* reply, void* session, bool valid_interface,
        int32_t calling_pid, int32_t transaction);
void native_activity_manager_managed_crash_context_destroy(void* context);
void native_activity_manager_managed_crash_status_message_destroy(char* message);
NativeActivityManagerManagedCrashStatus native_activity_manager_get_memory_trim_level(
        void* context, uint32_t calling_uid, int32_t* level);
NativeActivityManagerManagedCrashStatus native_activity_manager_handle_incoming_user(
        void* context, int32_t pid, int32_t uid, int32_t requested, bool allow_all,
        bool require_full, const NativeActivityManagerManagedCrashString* name,
        const NativeActivityManagerManagedCrashString* package, int32_t* resolved);
NativeActivityManagerManagedCrashStatus native_activity_manager_handle_managed_crash(
        void* context, AIBinder* application_thread,
        const NativeActivityManagerManagedCrashInfo* crash_info, int32_t calling_pid,
        int32_t calling_uid);
int32_t native_activity_manager_managed_crash_write_original_failure(
        void* failure, void* session, AParcel* reply);
NativeActivityManagerManagedCrashStatus native_activity_manager_managed_crash_begin(void* session);
}

namespace android {
namespace {

constexpr uint32_t kOpenContentUri = IBinder::FIRST_CALL_TRANSACTION;
constexpr uint32_t kHandleApplicationCrash = IBinder::FIRST_CALL_TRANSACTION + 12;

const String16& activityManagerDescriptor() {
    static const String16 descriptor("android.app.IActivityManager");
    return descriptor;
}

class OwnedNdkBinder final {
public:
    explicit OwnedNdkBinder(const sp<IBinder>& binder)
          : mBinder(binder == nullptr ? nullptr : AIBinder_fromPlatformBinder(binder)) {}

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

    AIBinder* get() const { return mBinder; }

private:
    AIBinder* mBinder;
};

struct DecodedCrashInfo {
    std::optional<String16> exceptionHandlerClassName;
    std::optional<String16> exceptionClassName;
    std::optional<String16> exceptionMessage;
    std::optional<String16> throwFileName;
    std::optional<String16> throwClassName;
    std::optional<String16> throwMethodName;
    int32_t throwLineNumber;
    std::optional<String16> stackTrace;
    std::optional<String16> crashTag;
};

status_t writeStatus(Parcel* reply, NativeActivityManagerManagedCrashStatus status,
                    void* session = nullptr) {
    if (status.original_failure != nullptr) {
        // Transfer the same owned CF back to Rust; no Throwable or status is reconstructed
        // in C++. This synchronous call retains its original readout/source until release.
        std::optional<AParcel> borrowed;
        if (reply != nullptr) borrowed.emplace(nullptr, reply, false);
        const status_t result = native_activity_manager_managed_crash_write_original_failure(
                status.original_failure, session, borrowed ? &*borrowed : nullptr);
        native_activity_manager_managed_crash_status_message_destroy(status.message);
        return result;
    }
    if (reply == nullptr) {
        native_activity_manager_managed_crash_status_message_destroy(status.message);
        return BAD_VALUE;
    }
    status_t result;
    if (status.exception_code == binder::Status::EX_NONE) {
        result = reply->writeNoException();
    } else {
        const char* message =
                status.message != nullptr ? status.message : "Native managed-crash ingress failure";
        result = binder::Status::fromExceptionCode(status.exception_code, String8(message))
                         .writeToParcel(reply);
    }
    native_activity_manager_managed_crash_status_message_destroy(status.message);
    return result;
}

// The same JavaBBinder entry/finally used by the existing hang/render receivers.
// This owns no service, state or Parcel and completes every transaction-13 exit.
class ManagedCrashTransactionScope final {
public:
    ManagedCrashTransactionScope(const Parcel& request, Parcel* reply, uint32_t flags)
          : mRequest(request), mReply(reply) {
        constexpr char kClass[] = "com.android.server.am.ActivityManagerService";
        constexpr char kMethod[] = "handleApplicationCrash";
        constexpr char kTrace[] = "AIDL::java::IActivityManager::handleApplicationCrash::server";
        session = native_framework_binder_dispatch_platform_begin(
                reinterpret_cast<const uint8_t*>(kTrace), sizeof(kTrace) - 1,
                reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
                reinterpret_cast<const uint8_t*>(kMethod), sizeof(kMethod) - 1,
                static_cast<int32_t>(kHandleApplicationCrash), flags);
    }
    ~ManagedCrashTransactionScope() {
        native_framework_binder_dispatch_platform_end(session, &mRequest, mReply);
    }
    ManagedCrashTransactionScope(const ManagedCrashTransactionScope&) = delete;
    ManagedCrashTransactionScope& operator=(const ManagedCrashTransactionScope&) = delete;

    void* session;

private:
    const Parcel& mRequest;
    Parcel* const mReply;
};

NativeActivityManagerManagedCrashString toWireString(const std::optional<String16>& value) {
    if (!value.has_value()) {
        return {nullptr, 0, 0};
    }
    return {value->string(), value->size(), 1};
}

NativeActivityManagerManagedCrashInfo toWireCrashInfo(const DecodedCrashInfo& value) {
    return {toWireString(value.exceptionHandlerClassName),
            toWireString(value.exceptionClassName),
            toWireString(value.exceptionMessage),
            toWireString(value.throwFileName),
            toWireString(value.throwClassName),
            toWireString(value.throwMethodName),
            value.throwLineNumber,
            toWireString(value.stackTrace),
            toWireString(value.crashTag)};
}

status_t readCrashInfo(const Parcel& data, std::optional<DecodedCrashInfo>* crash_info) {
    // Parcel.writeTypedObject writes zero for null and a nonzero presence word otherwise. Match
    // Parcel.readTypedObject's nonzero test exactly rather than treating only one as present.
    int32_t present;
    if (data.readInt32(&present) != OK) return BAD_VALUE;
    if (present == 0) {
        crash_info->reset();
        return OK;
    }

    // ApplicationErrorReport.ParcelableCrashInfo delegates to CrashInfo.writeToParcel with no
    // size header. The field order below is API-34's exact Java order, including nullable String
    // values and the one signed line number.
    DecodedCrashInfo decoded;
    if (data.readString16(&decoded.exceptionHandlerClassName) != OK ||
        data.readString16(&decoded.exceptionClassName) != OK ||
        data.readString16(&decoded.exceptionMessage) != OK ||
        data.readString16(&decoded.throwFileName) != OK ||
        data.readString16(&decoded.throwClassName) != OK ||
        data.readString16(&decoded.throwMethodName) != OK ||
        data.readInt32(&decoded.throwLineNumber) != OK ||
        data.readString16(&decoded.stackTrace) != OK ||
        data.readString16(&decoded.crashTag) != OK) {
        return BAD_VALUE;
    }
    *crash_info = decoded;
    return OK;
}

class ManagedCrashActivityManagerBinder final : public BBinder {
public:
    ManagedCrashActivityManagerBinder(void* context, const sp<IBinder>& generated_prefix,
                                      const sp<IBinder>& extension)
          : mContext(context), mGeneratedPrefix(generated_prefix) {
        setExtension(extension);
    }

    ~ManagedCrashActivityManagerBinder() override {
        native_activity_manager_managed_crash_context_destroy(mContext);
    }

    const String16& getInterfaceDescriptor() const override { return activityManagerDescriptor(); }

protected:
    status_t onTransact(uint32_t transaction_code, const Parcel& data, Parcel* reply,
                        uint32_t flags) override {
        // Same original activity Binder: SHELL_COMMAND envelope or API-34 hang transaction160.
        // Keep the shell callback rather than NDK's handleShellCommand path, which discards it.
        if (transaction_code == IBinder::SHELL_COMMAND_TRANSACTION ||
                transaction_code == IBinder::FIRST_CALL_TRANSACTION + 159) {
            const bool shell = transaction_code == IBinder::SHELL_COMMAND_TRANSACTION;
            constexpr char kClass[] = "com.android.server.am.ActivityManagerService";
            const char* method = shell ? "onShellCommand" : "hang";
            const char* trace = shell ? "AIDL::java::IBinder::shellCommand::server" :
                    "AIDL::java::IActivityManager::hang::server";
            void* const session = native_framework_binder_dispatch_platform_begin(
                    reinterpret_cast<const uint8_t*>(trace), strlen(trace),
                    reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
                    reinterpret_cast<const uint8_t*>(method), strlen(method),
                    static_cast<int32_t>(transaction_code), flags);
            if (native_framework_binder_dispatch_mode(session) == 3) {
                native_framework_binder_dispatch_platform_end(session, &data, reply);
                return UNKNOWN_TRANSACTION;
            }
            std::optional<Parcel> temporary;
            if (reply == nullptr) temporary.emplace();
            Parcel* const actualReply = reply == nullptr ? &*temporary : reply;
            const bool valid = shell || data.checkInterface(this);
            const AParcel in = AParcel::readOnly(nullptr, &data);
            AParcel out(nullptr, actualReply, false);
            const status_t result = native_activity_manager_hang_receiver(
                    mContext, &in, &out, session, shell, valid, reply != nullptr,
                    static_cast<int32_t>(transaction_code));
            // The Rust receiver borrows the session. The platform end call consumes it.
            native_framework_binder_dispatch_platform_end(session, &data, actualReply);
            return result;
        }
        if (transaction_code >= kOpenContentUri && transaction_code < kHandleApplicationCrash) {
            // Preserve the generated Rust prefix byte-for-byte, including oneway flags and the
            // inbound Binder thread's current caller identity. No Parcel field is consumed here.
            return mGeneratedPrefix->transact(transaction_code, data, reply, flags);
        }
        if (transaction_code == IBinder::FIRST_CALL_TRANSACTION + 203 ||
                transaction_code == IBinder::FIRST_CALL_TRANSACTION + 204) {
            constexpr char kClass[] = "com.android.server.am.ActivityManagerService";
            const bool renderThread = transaction_code == IBinder::FIRST_CALL_TRANSACTION + 203;
            const std::string_view method = renderThread ? "setRenderThread" : "setHasTopUi";
            const std::string_view trace = renderThread
                    ? "AIDL::java::IActivityManager::setRenderThread::server"
                    : "AIDL::java::IActivityManager::setHasTopUi::server";
            void* const session = native_framework_binder_dispatch_platform_begin(
                    reinterpret_cast<const uint8_t*>(trace.data()), trace.size(),
                    reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
                    reinterpret_cast<const uint8_t*>(method.data()), method.size(),
                    static_cast<int32_t>(transaction_code), flags);
            if (native_framework_binder_dispatch_mode(session) == 3) {
                native_framework_binder_dispatch_platform_end(session, &data, reply);
                return UNKNOWN_TRANSACTION;
            }
            std::optional<Parcel> temporary;
            if (reply == nullptr) temporary.emplace();
            Parcel* const actualReply = reply == nullptr ? &*temporary : reply;
            // checkInterface consumes the original token/policy/work-source header.
            // Its mature policy callback keeps the Native StrictMode state synchronized.
            const bool valid = data.checkInterface(this);
            const AParcel in = AParcel::readOnly(nullptr, &data);
            AParcel out(nullptr, actualReply, false);
            const status_t result = native_activity_manager_ui_process_receiver(
                    mContext, &in, &out, session, valid, IPCThreadState::self()->getCallingPid(),
                    static_cast<int32_t>(transaction_code));
            // The Rust receiver borrows the session. The platform end call consumes it.
            native_framework_binder_dispatch_platform_end(session, &data, actualReply);
            return result;
        }
        // Verified API-34 Stub transaction197; no arguments and no identity clear/restore.
        if (transaction_code == IBinder::FIRST_CALL_TRANSACTION + 196) {
            if (reply == nullptr || !data.checkInterface(this)) {
                return reply == nullptr ? BAD_VALUE : PERMISSION_DENIED;
            }
            int32_t level = 0;
            auto status = native_activity_manager_get_memory_trim_level(
                    mContext, IPCThreadState::self()->getCallingUid(), &level);
            const bool success = status.original_failure == nullptr &&
                    status.exception_code == binder::Status::EX_NONE;
            const status_t result = writeStatus(reply, status);
            return result == OK && success ? reply->writeInt32(level) : result;
        }
        // API-34 IActivityManager.Stub transaction95, including its exact argument order and
        // enforceNoDataAvail. The identity is supplied by the caller, not recaptured here.
        if (transaction_code == IBinder::FIRST_CALL_TRANSACTION + 94) {
            if (reply == nullptr || !data.checkInterface(this)) {
                return reply == nullptr ? BAD_VALUE : PERMISSION_DENIED;
            }
            const int32_t pid = data.readInt32();
            const int32_t uid = data.readInt32();
            const int32_t requested = data.readInt32();
            const bool allow_all = data.readBool();
            const bool require_full = data.readBool();
            // Java Parcel.readString preserves null separately from the zero-length string.
            auto readText = [&data]() -> NativeActivityManagerManagedCrashString {
                size_t length = 0;
                const char16_t* chars = data.readString16Inplace(&length);
                return {chars, chars == nullptr ? 0 : length,
                        static_cast<uint8_t>(chars != nullptr)};
            };
            const auto name = readText();
            const auto package = readText();
            const binder::Status no_extra_data = data.enforceNoDataAvail();
            if (!no_extra_data.isOk()) return no_extra_data.writeToParcel(reply);
            int32_t resolved = 0;
            auto status = native_activity_manager_handle_incoming_user(
                    mContext, pid, uid, requested, allow_all, require_full,
                    &name, &package, &resolved);
            const bool success = status.original_failure == nullptr &&
                    status.exception_code == binder::Status::EX_NONE;
            const status_t result = writeStatus(reply, status);
            return result == OK && success ? reply->writeInt32(resolved) : result;
        }
        if (transaction_code != kHandleApplicationCrash) {
            // Known API-34 notifyCleartextNetwork: the actual in-process NMS consumer uses
            // the attached original local interface. Its remote decoder is still unfinished;
            // UNKNOWN_TRANSACTION would let a proxy consume an empty reply as false success.
            if (transaction_code == IBinder::FIRST_CALL_TRANSACTION + 178) {
                return INVALID_OPERATION;
            }
            return BBinder::onTransact(transaction_code, data, reply, flags);
        }
        ManagedCrashTransactionScope dispatch(data, reply, flags);
        if (native_framework_binder_dispatch_mode(dispatch.session) == 3) return UNKNOWN_TRANSACTION;
        if (reply == nullptr) return BAD_VALUE;
        const auto entry = native_activity_manager_managed_crash_begin(dispatch.session);
        if (entry.original_failure != nullptr || entry.exception_code != binder::Status::EX_NONE) {
            return writeStatus(reply, entry, dispatch.session);
        }
        if (!data.checkInterface(this)) return PERMISSION_DENIED;

        // Capture the original inbound identity before crossing from libbinder into Rust. Neither
        // this bridge nor Rust clears it; AppErrors owns its API-34 clear/restore boundary.
        const int32_t calling_pid = IPCThreadState::self()->getCallingPid();
        const int32_t calling_uid = IPCThreadState::self()->getCallingUid();

        sp<IBinder> application_thread;
        if (data.readNullableStrongBinder(&application_thread) != OK) return BAD_VALUE;
        std::optional<DecodedCrashInfo> crash_info;
        if (readCrashInfo(data, &crash_info) != OK) return BAD_VALUE;

        // AIDL's generated API-34 stub performs enforceNoDataAvail after both arguments. Return
        // the same exception parcel rather than allowing trailing bytes to change AppErrors work.
        const binder::Status no_extra_data = data.enforceNoDataAvail();
        if (!no_extra_data.isOk()) return no_extra_data.writeToParcel(reply);

        OwnedNdkBinder application_thread_ndk(application_thread);
        if (application_thread != nullptr && application_thread_ndk.get() == nullptr) {
            return DEAD_OBJECT;
        }
        std::optional<NativeActivityManagerManagedCrashInfo> crash_info_wire;
        if (crash_info.has_value()) {
            crash_info_wire = toWireCrashInfo(crash_info.value());
        }
        NativeActivityManagerManagedCrashStatus status =
                native_activity_manager_handle_managed_crash(mContext,
                                                             application_thread_ndk.release(),
                                                             crash_info_wire.has_value()
                                                                     ? &crash_info_wire.value()
                                                                     : nullptr,
                                                             calling_pid, calling_uid);
        return writeStatus(reply, status, dispatch.session);
    }

private:
    void* const mContext;
    const sp<IBinder> mGeneratedPrefix;
};

} // namespace
} // namespace android

extern "C" AIBinder* native_activity_manager_managed_crash_binder_create(void* context,
                                                                         AIBinder* generated_prefix,
                                                                         AIBinder* extension) {
    if (context == nullptr || generated_prefix == nullptr || extension == nullptr) return nullptr;
    android::sp<android::IBinder> prefix = AIBinder_toPlatformBinder(generated_prefix);
    android::sp<android::IBinder> component_extension = AIBinder_toPlatformBinder(extension);
    if (prefix == nullptr || component_extension == nullptr) return nullptr;
    android::sp<android::ManagedCrashActivityManagerBinder> service =
            android::sp<android::ManagedCrashActivityManagerBinder>::make(context, prefix,
                                                                          component_extension);
    return AIBinder_fromPlatformBinder(service);
}
