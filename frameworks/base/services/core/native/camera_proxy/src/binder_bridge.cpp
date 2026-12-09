// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "CameraService_proxy"

#include <android/hardware/BnCameraServiceProxy.h>
#include <android/hardware/ICameraService.h>
#include <binder/IPCThreadState.h>
#include <binder/IServiceManager.h>
#include <private/android_filesystem_config.h>
#include <utils/Log.h>

#include <mutex>
#include <vector>

namespace {
struct Callbacks {
    void (*release)(void*);
    int32_t (*ping)(void*);
    void (*camera_died)(void*);
};

class NativeCameraProxy final : public android::hardware::BnCameraServiceProxy {
public:
    NativeCameraProxy(void* owner, Callbacks callbacks) : mOwner(owner), mCallbacks(callbacks) {}
    ~NativeCameraProxy() override { mCallbacks.release(mOwner); }

    android::binder::Status pingForUserUpdate() override {
        if (android::IPCThreadState::self()->getCallingUid() != AID_CAMERASERVER) {
            ALOGE("Calling UID %u does not match cameraserver UID", android::IPCThreadState::self()->getCallingUid());
            return android::binder::Status::ok();
        }
        const int32_t result = mCallbacks.ping(mOwner);
        return result == 0 ? android::binder::Status::ok()
                           : android::binder::Status::fromStatusT(result);
    }

    android::binder::Status notifyCameraState(
            const android::hardware::CameraSessionStats&) override {
        if (android::IPCThreadState::self()->getCallingUid() != AID_CAMERASERVER) {
            ALOGE("Calling UID %u does not match cameraserver UID", android::IPCThreadState::self()->getCallingUid());
            return android::binder::Status::ok();
        }
        ALOGE("Camera usage state path has not been connected to Audio/WMS/Stats owners");
        return android::binder::Status::fromExceptionCode(
                android::binder::Status::EX_UNSUPPORTED_OPERATION,
                "Camera usage state path is not connected");
    }

    android::binder::Status getRotateAndCropOverride(
            const android::String16&, int, int, int* result) override {
        if (android::IPCThreadState::self()->getCallingUid() != AID_CAMERASERVER) {
            ALOGE("Calling UID %u does not match cameraserver UID", android::IPCThreadState::self()->getCallingUid());
            *result = 0;
            return android::binder::Status::ok();
        }
        ALOGE("Camera rotate/crop path has not been connected to ATMS/Compat/Display owners");
        return android::binder::Status::fromExceptionCode(
                android::binder::Status::EX_UNSUPPORTED_OPERATION,
                "Camera rotate/crop path is not connected");
    }

    android::binder::Status getAutoframingOverride(const android::String16&, int* result) override {
        // API-34 CameraServiceProxy returns CONTROL_AUTOFRAMING_OFF unconditionally.
        *result = 0;
        return android::binder::Status::ok();
    }

    android::binder::Status isCameraDisabled(int, bool*) override {
        ALOGE("Camera DevicePolicy query path has not been connected");
        return android::binder::Status::fromExceptionCode(
                android::binder::Status::EX_UNSUPPORTED_OPERATION,
                "Camera DevicePolicy query path is not connected");
    }

    void initDeathRecipient() {
        mDeathRecipient = new DeathRecipient(this);
    }

    android::sp<android::hardware::ICameraService> cameraService() {
        std::lock_guard<std::mutex> guard(mCameraLock);
        if (mCameraService != nullptr) return mCameraService;
        auto binder = android::defaultServiceManager()->checkService(android::String16("media.camera"));
        if (binder == nullptr) return nullptr;
        if (binder->linkToDeath(mDeathRecipient) != android::OK) {
            ALOGW("Could not link to death of native camera service");
            return nullptr;
        }
        mCameraService = android::interface_cast<android::hardware::ICameraService>(binder);
        return mCameraService;
    }

private:
    class DeathRecipient final : public android::IBinder::DeathRecipient {
    public:
        explicit DeathRecipient(const android::sp<NativeCameraProxy>& owner) : mOwner(owner) {}
        void binderDied(const android::wp<android::IBinder>&) override {
            if (auto owner = mOwner.promote()) owner->cameraDied();
        }
    private:
        android::wp<NativeCameraProxy> mOwner;
    };

    void cameraDied() {
        {
            std::lock_guard<std::mutex> guard(mCameraLock);
            mCameraService.clear();
        }
        mCallbacks.camera_died(mOwner);
    }

    void* const mOwner;
    const Callbacks mCallbacks;
    std::mutex mCameraLock;
    android::sp<DeathRecipient> mDeathRecipient;
    android::sp<android::hardware::ICameraService> mCameraService;
};

android::sp<NativeCameraProxy> sProxy;
} // namespace

extern "C" int32_t native_camera_proxy_publish(void* owner, Callbacks callbacks) {
    if (owner == nullptr || callbacks.release == nullptr || callbacks.ping == nullptr ||
        callbacks.camera_died == nullptr || sProxy != nullptr) {
        if (owner != nullptr && callbacks.release != nullptr) callbacks.release(owner);
        return android::BAD_VALUE;
    }
    android::sp<NativeCameraProxy> proxy = new NativeCameraProxy(owner, callbacks);
    proxy->initDeathRecipient();
    const auto result = android::defaultServiceManager()->addService(
            android::String16("media.camera.proxy"), proxy);
    if (result == android::OK) sProxy = proxy;
    return result;
}

extern "C" int32_t native_camera_proxy_notify_users(const int32_t* ids, size_t length) {
    if (sProxy == nullptr || (ids == nullptr && length != 0)) return android::BAD_VALUE;
    auto camera = sProxy->cameraService();
    if (camera == nullptr) return android::NAME_NOT_FOUND;
    std::vector<int32_t> values;
    if (length != 0) values.assign(ids, ids + length);
    const auto result = camera->notifySystemEvent(
            android::hardware::ICameraService::EVENT_USER_SWITCHED, values);
    return result.isOk() ? android::OK : android::FAILED_TRANSACTION;
}

extern "C" int32_t native_camera_proxy_notify_device_state(int64_t state) {
    if (sProxy == nullptr) return android::BAD_VALUE;
    auto camera = sProxy->cameraService();
    if (camera == nullptr) return android::NAME_NOT_FOUND;
    const auto result = camera->notifyDeviceStateChange(state);
    return result.isOk() ? android::OK : android::FAILED_TRANSACTION;
}
