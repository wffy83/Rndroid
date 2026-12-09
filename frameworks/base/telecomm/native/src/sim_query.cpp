// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original API-34 ITelecomService client wire for TelecomManager's two SIM queries.
// No PhoneAccountRegistrar, permission policy, cache or service authority lives in this bridge.
#include <android/binder_libbinder.h>
#include <binder/IBinder.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <utils/String16.h>
#include <utils/String8.h>
#include <cstddef>
#include <cstdint>
#include <optional>

namespace {
struct Text { const char16_t* data; size_t length; bool present; };
struct Account { Text package; Text klass; Text id; int32_t user; };
struct Status {
    int32_t exception;
    int32_t transaction;
    int32_t service;
    const uint8_t* message;
    size_t message_length;
};
using Receive = void (*)(void*, const Status*, const Account*);
Text view(const std::optional<android::String16>& text) {
    return text ? Text{text->string(), text->size(), true} : Text{nullptr, 0, false};
}
void report(Receive receive, void* context, const android::binder::Status& status,
            const Account* account = nullptr) {
    const auto& message = status.exceptionMessage();
    const Status value{status.exceptionCode(), status.transactionError(),
                       status.serviceSpecificErrorCode(),
                       reinterpret_cast<const uint8_t*>(message.string()), message.size()};
    receive(context, &value, account);
}
}

extern "C" void native_telecom_sim_query(AIBinder* raw, bool for_user, int32_t id,
        const char16_t* package, size_t length, Receive receive, void* context) {
    using namespace android;
    const sp<IBinder> service = AIBinder_toPlatformBinder(raw);
    Parcel data, reply;
    status_t status = data.writeInterfaceToken(String16("com.android.internal.telecom.ITelecomService"));
    if (status == OK) status = data.writeInt32(id);
    if (status == OK) status = data.writeString16(String16(package, length));
    if (status != OK) {
        report(receive, context, binder::Status::fromStatusT(status));
        return;
    }
    // Verified against the existing Soong-generated API-34 ITelecomService.java. These are
    // synchronous transactions; calling identity is not cleared or reconstructed in the client.
    status = service->transact(IBinder::FIRST_CALL_TRANSACTION + (for_user ? 14 : 13), data, &reply, 0);
    if (status != OK && status != UNKNOWN_TRANSACTION) {
        report(receive, context, binder::Status::fromStatusT(status));
        return;
    }
    // The unversioned Java Proxy ignores transact(false). Empty Parcel.readInt returns zero,
    // so an empty reply is no exception plus a null typed object, not a caught RemoteException.
    if (reply.dataAvail() == 0) {
        report(receive, context, binder::Status::ok());
        return;
    }
    binder::Status remote;
    status = remote.readFromParcel(reply); // Existing shared StrictMode reply handling remains here.
    if (status != OK) {
        report(receive, context, binder::Status::fromStatusT(status));
        return;
    }
    if (!remote.isOk() || reply.readInt32() == 0) {
        report(receive, context, remote);
        return;
    }
    // PhoneAccountHandle: ComponentName's two non-null strings, nullable id, UserHandle int.
    // No Parcelable size header or extra nested presence word occurs in this Java wire.
    std::optional<String16> component_package, component_class, account_id;
    (void)reply.readString16(&component_package);
    if (!component_package) {
        report(receive, context, binder::Status::fromExceptionCode(
                binder::Status::EX_NULL_POINTER, "package name is null"));
        return;
    }
    (void)reply.readString16(&component_class);
    if (!component_class) {
        report(receive, context, binder::Status::fromExceptionCode(
                binder::Status::EX_NULL_POINTER, "class name is null"));
        return;
    }
    (void)reply.readString16(&account_id);
    const Account account{view(component_package), view(component_class), view(account_id),
                          reply.readInt32()};
    report(receive, context, remote, &account);
}
