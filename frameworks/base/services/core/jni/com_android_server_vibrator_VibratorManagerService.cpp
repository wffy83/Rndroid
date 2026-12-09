/*
 * Copyright (C) 2020 The Android Open Source Project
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
// Modified for the Native Android port.

#define LOG_TAG "VibratorManagerService"

#if defined(NATIVE_ANDROID_RUNTIME)
#include "native_vibrator_manager.h"
#else
#include <nativehelper/JNIHelp.h>
#include "android_runtime/AndroidRuntime.h"
#include "core_jni_helpers.h"
#include "jni.h"
#endif

#include <utils/Log.h>
#include <utils/misc.h>

#include <vibratorservice/VibratorManagerHalController.h>

#include "com_android_server_vibrator_VibratorManagerService.h"

namespace android {

#if !defined(NATIVE_ANDROID_RUNTIME)
static JavaVM* sJvm = nullptr;
static jmethodID sMethodIdOnComplete;
#endif
static std::mutex gManagerMutex;
static vibrator::ManagerHalController* gManager GUARDED_BY(gManagerMutex) = nullptr;

class NativeVibratorManagerService {
public:
#if defined(NATIVE_ANDROID_RUNTIME)
    explicit NativeVibratorManagerService(NativeVibratorManagerListener listener)
          : mHal(std::make_unique<vibrator::ManagerHalController>()),
            mCallbackListener(std::make_shared<Listener>(listener)) {
        LOG_ALWAYS_FATAL_IF(mHal == nullptr, "Unable to find reference to vibrator manager hal");
        LOG_ALWAYS_FATAL_IF(listener.context == nullptr || listener.complete == nullptr ||
                                   listener.release == nullptr,
                           "Unable to retain vibration callback handler");
    }
    ~NativeVibratorManagerService() = default;
#else
    NativeVibratorManagerService(JNIEnv* env, jobject callbackListener)
          : mHal(std::make_unique<vibrator::ManagerHalController>()),
            mCallbackListener(env->NewGlobalRef(callbackListener)) {
        LOG_ALWAYS_FATAL_IF(mHal == nullptr, "Unable to find reference to vibrator manager hal");
        LOG_ALWAYS_FATAL_IF(mCallbackListener == nullptr,
                            "Unable to create global reference to vibration callback handler");
    }

    ~NativeVibratorManagerService() {
        auto jniEnv = GetOrAttachJNIEnvironment(sJvm);
        jniEnv->DeleteGlobalRef(mCallbackListener);
    }
#endif

    vibrator::ManagerHalController* hal() const { return mHal.get(); }

    std::function<void()> createCallback(int64_t vibrationId) {
#if defined(NATIVE_ANDROID_RUNTIME)
        return [vibrationId, listener = mCallbackListener]() {
            listener->value.complete(listener->value.context, vibrationId);
        };
#else
        return [vibrationId, this]() {
            auto jniEnv = GetOrAttachJNIEnvironment(sJvm);
            jniEnv->CallVoidMethod(mCallbackListener, sMethodIdOnComplete, vibrationId);
        };
#endif
    }

private:
    const std::unique_ptr<vibrator::ManagerHalController> mHal;
#if defined(NATIVE_ANDROID_RUNTIME)
    struct Listener {
        explicit Listener(NativeVibratorManagerListener value) : value(value) {}
        ~Listener() { value.release(value.context); }
        NativeVibratorManagerListener value;
    };
    const std::shared_ptr<Listener> mCallbackListener;
#else
    const jobject mCallbackListener;
#endif
};

vibrator::ManagerHalController* android_server_vibrator_VibratorManagerService_getManager() {
    std::lock_guard<std::mutex> lock(gManagerMutex);
    return gManager;
}

static void destroyNativeService(void* ptr) {
    NativeVibratorManagerService* service = reinterpret_cast<NativeVibratorManagerService*>(ptr);
    if (service) {
        std::lock_guard<std::mutex> lock(gManagerMutex);
        gManager = nullptr;
        delete service;
    }
}

static bool triggerSyncedImpl(NativeVibratorManagerService* service, int64_t vibrationId) {
    if (service == nullptr) {
        ALOGE("nativeTriggerSynced failed because native service was not initialized");
        return false;
    }
    auto callback = service->createCallback(vibrationId);
    return service->hal()->triggerSynced(callback).isOk();
}

#if defined(NATIVE_ANDROID_RUNTIME)
extern "C" void* native_vibrator_manager_create(NativeVibratorManagerListener listener) {
    auto service = std::make_unique<NativeVibratorManagerService>(listener);
    {
        std::lock_guard<std::mutex> lock(gManagerMutex);
        gManager = service->hal();
    }
    return service.release();
}
extern "C" void native_vibrator_manager_destroy(void* service) {
    destroyNativeService(service);
}
extern "C" int64_t native_vibrator_manager_capabilities(void* ptr) {
    auto* service = static_cast<NativeVibratorManagerService*>(ptr);
    if (service == nullptr) {
        ALOGE("nativeGetCapabilities failed because native service was not initialized");
        return 0;
    }
    auto result = service->hal()->getCapabilities();
    return result.isOk() ? static_cast<int64_t>(result.value()) : 0;
}
extern "C" void native_vibrator_manager_ids(void* ptr, void* output,
        void (*receive)(void*, bool, const int32_t*, size_t)) {
    auto* service = static_cast<NativeVibratorManagerService*>(ptr);
    if (service == nullptr) {
        ALOGE("nativeGetVibratorIds failed because native service was not initialized");
        receive(output, false, nullptr, 0);
        return;
    }
    auto result = service->hal()->getVibratorIds();
    if (!result.isOk()) {
        receive(output, false, nullptr, 0);
        return;
    }
    const auto& ids = result.value();
    receive(output, true, ids.data(), ids.size());
}
extern "C" void native_vibrator_manager_cancel_synced(void* ptr) {
    auto* service = static_cast<NativeVibratorManagerService*>(ptr);
    if (service == nullptr) {
        ALOGE("nativeCancelSynced failed because native service was not initialized");
        return;
    }
    service->hal()->cancelSynced();
}
extern "C" bool native_vibrator_manager_prepare_synced(void* ptr, const int32_t* vibratorIds,
                                                       size_t count) {
    auto* service = static_cast<NativeVibratorManagerService*>(ptr);
    if (service == nullptr) {
        ALOGE("nativePrepareSynced failed because native service was not initialized");
        return false;
    }
    std::vector<int32_t> ids;
    if (count != 0) ids.assign(vibratorIds, vibratorIds + count);
    return service->hal()->prepareSynced(ids).isOk();
}
extern "C" bool native_vibrator_manager_trigger_synced(void* ptr, int64_t vibrationId) {
    return triggerSyncedImpl(static_cast<NativeVibratorManagerService*>(ptr), vibrationId);
}
#else
static jlong nativeInit(JNIEnv* env, jclass /* clazz */, jobject callbackListener) {
    std::unique_ptr<NativeVibratorManagerService> service =
            std::make_unique<NativeVibratorManagerService>(env, callbackListener);
    {
        std::lock_guard<std::mutex> lock(gManagerMutex);
        gManager = service->hal();
    }
    return reinterpret_cast<jlong>(service.release());
}

static jlong nativeGetFinalizer(JNIEnv* /* env */, jclass /* clazz */) {
    return static_cast<jlong>(reinterpret_cast<uintptr_t>(&destroyNativeService));
}

static jlong nativeGetCapabilities(JNIEnv* env, jclass /* clazz */, jlong servicePtr) {
    NativeVibratorManagerService* service =
            reinterpret_cast<NativeVibratorManagerService*>(servicePtr);
    if (service == nullptr) {
        ALOGE("nativeGetCapabilities failed because native service was not initialized");
        return 0;
    }
    auto result = service->hal()->getCapabilities();
    return result.isOk() ? static_cast<jlong>(result.value()) : 0;
}

static jintArray nativeGetVibratorIds(JNIEnv* env, jclass /* clazz */, jlong servicePtr) {
    NativeVibratorManagerService* service =
            reinterpret_cast<NativeVibratorManagerService*>(servicePtr);
    if (service == nullptr) {
        ALOGE("nativeGetVibratorIds failed because native service was not initialized");
        return nullptr;
    }
    auto result = service->hal()->getVibratorIds();
    if (!result.isOk()) {
        return nullptr;
    }
    std::vector<int32_t> vibratorIds = result.value();
    jintArray ids = env->NewIntArray(vibratorIds.size());
    env->SetIntArrayRegion(ids, 0, vibratorIds.size(), reinterpret_cast<jint*>(vibratorIds.data()));
    return ids;
}

static jboolean nativePrepareSynced(JNIEnv* env, jclass /* clazz */, jlong servicePtr,
                                    jintArray vibratorIds) {
    NativeVibratorManagerService* service =
            reinterpret_cast<NativeVibratorManagerService*>(servicePtr);
    if (service == nullptr) {
        ALOGE("nativePrepareSynced failed because native service was not initialized");
        return JNI_FALSE;
    }
    jsize size = env->GetArrayLength(vibratorIds);
    std::vector<int32_t> ids(size);
    env->GetIntArrayRegion(vibratorIds, 0, size, reinterpret_cast<jint*>(ids.data()));
    return service->hal()->prepareSynced(ids).isOk() ? JNI_TRUE : JNI_FALSE;
}

static jboolean nativeTriggerSynced(JNIEnv* env, jclass /* clazz */, jlong servicePtr,
                                    jlong vibrationId) {
    return triggerSyncedImpl(reinterpret_cast<NativeVibratorManagerService*>(servicePtr),
                             vibrationId) ? JNI_TRUE : JNI_FALSE;
}

static void nativeCancelSynced(JNIEnv* env, jclass /* clazz */, jlong servicePtr) {
    NativeVibratorManagerService* service =
            reinterpret_cast<NativeVibratorManagerService*>(servicePtr);
    if (service == nullptr) {
        ALOGE("nativeCancelSynced failed because native service was not initialized");
        return;
    }
    service->hal()->cancelSynced();
}

inline static constexpr auto sNativeInitMethodSignature =
        "(Lcom/android/server/vibrator/VibratorManagerService$OnSyncedVibrationCompleteListener;)J";

static const JNINativeMethod method_table[] = {
        {"nativeInit", sNativeInitMethodSignature, (void*)nativeInit},
        {"nativeGetFinalizer", "()J", (void*)nativeGetFinalizer},
        {"nativeGetCapabilities", "(J)J", (void*)nativeGetCapabilities},
        {"nativeGetVibratorIds", "(J)[I", (void*)nativeGetVibratorIds},
        {"nativePrepareSynced", "(J[I)Z", (void*)nativePrepareSynced},
        {"nativeTriggerSynced", "(JJ)Z", (void*)nativeTriggerSynced},
        {"nativeCancelSynced", "(J)V", (void*)nativeCancelSynced},
};

int register_android_server_vibrator_VibratorManagerService(JavaVM* jvm, JNIEnv* env) {
    sJvm = jvm;
    auto listenerClassName =
            "com/android/server/vibrator/VibratorManagerService$OnSyncedVibrationCompleteListener";
    jclass listenerClass = FindClassOrDie(env, listenerClassName);
    sMethodIdOnComplete = GetMethodIDOrDie(env, listenerClass, "onComplete", "(J)V");

    return jniRegisterNativeMethods(env, "com/android/server/vibrator/VibratorManagerService",
                                    method_table, NELEM(method_table));
}

#endif
}; // namespace android
