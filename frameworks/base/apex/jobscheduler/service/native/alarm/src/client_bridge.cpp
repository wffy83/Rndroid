// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_alarm/client_bridge.h"

#include <android/binder_libbinder.h>
#include <binder/Binder.h>
#include <binder/IBinder.h>
#include <binder/IServiceManager.h>
#include <binder/Parcel.h>
#include <utils/Errors.h>
#include <utils/String16.h>

#include <atomic>
#include <new>
#include <utility>

namespace {

constexpr uint32_t kSetTransaction = android::IBinder::FIRST_CALL_TRANSACTION;
constexpr uint32_t kRemoveTransaction = android::IBinder::FIRST_CALL_TRANSACTION + 3;
constexpr uint32_t kGetConfigVersionTransaction = android::IBinder::FIRST_CALL_TRANSACTION + 9;
constexpr uint32_t kDoAlarmTransaction = android::IBinder::FIRST_CALL_TRANSACTION;
constexpr uint32_t kAlarmCompleteTransaction = android::IBinder::FIRST_CALL_TRANSACTION;
constexpr int32_t kRtcWakeup = 0;

const android::String16 kAlarmManagerDescriptor(u"android.app.IAlarmManager");
const android::String16 kAlarmListenerDescriptor(u"android.app.IAlarmListener");
const android::String16 kAlarmCompleteDescriptor(u"android.app.IAlarmCompleteListener");
const android::String16 kAlarmServiceName(u"alarm");
const android::String16 kCallingPackage(u"android");
const android::String16 kListenerTag(u"OneTimePermissionUserManager");

android::status_t getAlarmService(android::sp<android::IBinder>* service) {
    if (service == nullptr) {
        return android::BAD_VALUE;
    }
    const android::sp<android::IServiceManager> serviceManager = android::defaultServiceManager();
    if (serviceManager == nullptr) {
        return android::NO_INIT;
    }
    *service = serviceManager->checkService(kAlarmServiceName);
    return *service != nullptr ? android::OK : android::NAME_NOT_FOUND;
}

android::status_t readException(const android::sp<android::IBinder>& service, uint32_t transaction,
                                const android::Parcel& data, android::Parcel* reply) {
    const android::status_t status = service->transact(transaction, data, reply);
    if (status != android::OK) {
        return status;
    }
    return reply->readExceptionCode();
}

android::status_t writeNullableAbsent(android::Parcel* data) {
    return data->writeInt32(0);
}

android::status_t setDirect(const android::sp<android::IBinder>& service,
                            const android::sp<android::IBinder>& listener, int32_t type,
                            int64_t triggerTimeMillis, int64_t windowLengthMillis,
                            const android::String16& listenerTag) {
    android::Parcel data;
    android::Parcel reply;
    android::status_t status;
    if ((status = data.writeInterfaceToken(kAlarmManagerDescriptor)) != android::OK ||
        (status = data.writeString16(kCallingPackage)) != android::OK ||
        (status = data.writeInt32(type)) != android::OK ||
        (status = data.writeInt64(triggerTimeMillis)) != android::OK ||
        (status = data.writeInt64(windowLengthMillis)) != android::OK ||
        (status = data.writeInt64(0)) != android::OK ||
        (status = data.writeInt32(0)) != android::OK ||
        (status = writeNullableAbsent(&data)) != android::OK ||
        (status = data.writeStrongBinder(listener)) != android::OK ||
        (status = data.writeString16(listenerTag)) != android::OK ||
        (status = writeNullableAbsent(&data)) != android::OK ||
        (status = writeNullableAbsent(&data)) != android::OK) {
        return status;
    }
    return readException(service, kSetTransaction, data, &reply);
}

} // namespace

struct NativeAlarmCompletion {
    android::sp<android::IBinder> callback;
    android::sp<android::IBinder> listener;
    std::atomic_bool completed = false;
};

namespace {

class PermissionAlarmListener final : public android::BBinder {
public:
    PermissionAlarmListener(void* context, NativeAlarmFireCallback onAlarm,
                            NativeAlarmContextDestroy destroy)
          : mContext(context), mOnAlarm(onAlarm), mDestroy(destroy) {}

    ~PermissionAlarmListener() override {
        if (mDestroy != nullptr) {
            mDestroy(mContext);
        }
    }

    const android::String16& getInterfaceDescriptor() const override {
        return kAlarmListenerDescriptor;
    }

protected:
    android::status_t onTransact(uint32_t code, const android::Parcel& data, android::Parcel* reply,
                                 uint32_t flags) override {
        if (code != kDoAlarmTransaction) {
            return android::BBinder::onTransact(code, data, reply, flags);
        }
        if (!data.checkInterface(this)) {
            return android::PERMISSION_DENIED;
        }
        const android::sp<android::IBinder> callback = data.readStrongBinder();
        const android::status_t readStatus = data.errorCheck();
        if (readStatus != android::OK) {
            return readStatus;
        }
        NativeAlarmCompletion* completion = new (std::nothrow)
                NativeAlarmCompletion{callback,
                                      android::sp<PermissionAlarmListener>::fromExisting(this)};
        if (completion == nullptr) {
            return android::NO_MEMORY;
        }
        mOnAlarm(mContext, completion);
        return android::OK;
    }

private:
    void* const mContext;
    const NativeAlarmFireCallback mOnAlarm;
    const NativeAlarmContextDestroy mDestroy;
};

} // namespace

struct NativeAlarmListener {
    android::sp<PermissionAlarmListener> listener;
};


extern "C" NativeAlarmListener* native_alarm_listener_create(void* context,
                                                             NativeAlarmFireCallback onAlarm,
                                                             NativeAlarmContextDestroy destroy) {
    if (context == nullptr || onAlarm == nullptr || destroy == nullptr) {
        return nullptr;
    }
    NativeAlarmListener* result = new (std::nothrow) NativeAlarmListener{};
    if (result == nullptr) {
        // No listener has observed the context, so ownership remains with the caller.
        return nullptr;
    }
    result->listener = android::sp<PermissionAlarmListener>::make(context, onAlarm, destroy);
    return result;
}


extern "C" int32_t native_alarm_set_exact_rtc_wakeup(NativeAlarmListener* listener,
                                                     int64_t triggerWallTimeMillis) {
    if (listener == nullptr || triggerWallTimeMillis < 0) {
        return android::BAD_VALUE;
    }
    android::sp<android::IBinder> service;
    android::status_t status = getAlarmService(&service);
    if (status != android::OK) {
        return status;
    }

    return setDirect(service, listener->listener, kRtcWakeup, triggerWallTimeMillis, 0,
                     kListenerTag);
}


extern "C" int32_t native_alarm_cancel(NativeAlarmListener* listener) {
    if (listener == nullptr) {
        return android::BAD_VALUE;
    }
    android::sp<android::IBinder> service;
    android::status_t status = getAlarmService(&service);
    if (status != android::OK) {
        return status;
    }

    android::Parcel data;
    android::Parcel reply;
    if ((status = data.writeInterfaceToken(kAlarmManagerDescriptor)) != android::OK ||
        (status = writeNullableAbsent(&data)) != android::OK ||
        (status = data.writeStrongBinder(listener->listener)) != android::OK) {
        return status;
    }
    return readException(service, kRemoveTransaction, data, &reply);
}

extern "C" void native_alarm_listener_release(NativeAlarmListener* listener) {
    delete listener;
}

extern "C" AIBinder* native_alarm_listener_binder(NativeAlarmListener* listener) {
    return listener == nullptr ? nullptr : AIBinder_fromPlatformBinder(listener->listener);
}

extern "C" int32_t native_alarm_completion_complete(NativeAlarmCompletion* completion) {
    if (completion == nullptr) {
        return android::BAD_VALUE;
    }
    if (completion->completed.exchange(true)) {
        return android::OK;
    }
    if (completion->callback == nullptr || completion->listener == nullptr) {
        return android::BAD_VALUE;
    }

    android::Parcel data;
    android::Parcel reply;
    android::status_t status = data.writeInterfaceToken(kAlarmCompleteDescriptor);
    if (status == android::OK) {
        status = data.writeStrongBinder(completion->listener);
    }
    if (status != android::OK) {
        return status;
    }
    return readException(completion->callback, kAlarmCompleteTransaction, data, &reply);
}

extern "C" void native_alarm_completion_release(NativeAlarmCompletion* completion) {
    delete completion;
}

extern "C" int32_t native_alarm_get_config_version(int32_t* configVersion) {
    if (configVersion == nullptr) {
        return android::BAD_VALUE;
    }
    android::sp<android::IBinder> service;
    android::status_t status = getAlarmService(&service);
    if (status != android::OK) {
        return status;
    }

    android::Parcel data;
    android::Parcel reply;
    if ((status = data.writeInterfaceToken(kAlarmManagerDescriptor)) != android::OK) {
        return status;
    }
    if ((status = readException(service, kGetConfigVersionTransaction, data, &reply)) !=
        android::OK) {
        return status;
    }
    return reply.readInt32(configVersion);
}
