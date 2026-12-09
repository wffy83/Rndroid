/*
 * Copyright (C) 2010 The Android Open Source Project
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

// PowerManagerService's existing C++ HAL/suspend owner, shared by both language carriers.
// Only its JNI carrier is outside this DSO; no duplicate HAL controller or suspend lockout.
#define LOG_TAG "PowerManagerService-JNI"

#include "PowerManagerServiceNative.h"
#include <aidl/android/system/suspend/ISystemSuspend.h>
#include <aidl/android/system/suspend/IWakeLock.h>
#include <android/hardware/power/Boost.h>
#include <android/hardware/power/Mode.h>
#include <android/system/suspend/ISuspendControlService.h>
#include <android/system/suspend/internal/ISuspendControlServiceInternal.h>
#include <android-base/chrono_utils.h>
#include <android/binder_manager.h>
#include <binder/IServiceManager.h>
#include <binder/Binder.h>
#include <gui/SurfaceComposerClient.h>
#include <hardware_legacy/power.h>
#include <powermanager/PowerHalController.h>
#include <utils/Log.h>
#include <cassert>
#include <array>
#include <limits>
#include <powermanager/PowerManager.h>
#include <utils/Timers.h>
#include <mutex>

using aidl::android::system::suspend::ISystemSuspend;
using aidl::android::system::suspend::IWakeLock;
using aidl::android::system::suspend::WakeLockType;
using android::hardware::power::Boost;
using android::hardware::power::Mode;
using android::system::suspend::ISuspendControlService;
namespace android {
static power::PowerHalController gPowerHalController;
// Original registration values, shared with its one JNI/Native implementation.
static std::array<nsecs_t, USER_ACTIVITY_EVENT_LAST + 1> gLastEventTime = [] {
    std::array<nsecs_t, USER_ACTIVITY_EVENT_LAST + 1> values;
    values.fill(std::numeric_limits<nsecs_t>::min());
    return values;
}();
static constexpr nsecs_t MIN_TIME_BETWEEN_USERACTIVITIES = 100 * 1000000L;
// Native form of the original JNI global reference. Only this reference's short
// storage loan is protected; no policy/HAL/callback/logging runs under it.
struct NativePowerActivityReference {
    NativePowerUserActivitySource source{};
    ~NativePowerActivityReference() {
        if (source.context != nullptr) { source.release(source.context); }
    }
};
static std::mutex gNativePowerActivitySourceMutex;
static NativePowerActivityReference gNativePowerActivitySource;
void resetPowerUserActivityTimes() {
    gLastEventTime.fill(std::numeric_limits<nsecs_t>::min());
}
void setNativePowerUserActivitySource(NativePowerUserActivitySource source) {
    NativePowerActivityReference retired;
    {
        std::lock_guard<std::mutex> lock(gNativePowerActivitySourceMutex);
        retired.source = gNativePowerActivitySource.source;
        gNativePowerActivitySource.source = source;
    }
    // The sole constructor publishes one transferred strong Arc. A former reference
    // retires after the storage loan, without another allocation/controller/state table.
}
void dispatchPowerUserActivity(int64_t eventTime, int32_t eventType, int32_t displayId,
                              void* context, PowerUserActivityNotify notify) {
    if (eventType >= 0 && eventType <= USER_ACTIVITY_EVENT_LAST) {
        nsecs_t now = systemTime(SYSTEM_TIME_MONOTONIC);
        if (eventTime > now) { eventTime = now; }
        if (gLastEventTime[eventType] + MIN_TIME_BETWEEN_USERACTIVITIES > eventTime) { return; }
        gLastEventTime[eventType] = eventTime;
        native_power_manager_set_boost(static_cast<int32_t>(Boost::INTERACTION), 0);
    }
    // Invalid event types still reach the original PMS callback without this gate's
    // clamp/boost. Division keeps the original nanoseconds_to_milliseconds contract.
    notify(context, nanoseconds_to_milliseconds(eventTime), eventType, displayId, 0);
}
static void notifyNativePowerActivity(void*, int64_t when, int32_t eventType,
                                     int32_t displayId, int32_t flags) {
    // Original callback reads the global PMS AFTER the HAL interaction, rather
    // than carrying an earlier service snapshot across that reentrant call.
    NativePowerActivityReference owner;
    {
        std::lock_guard<std::mutex> lock(gNativePowerActivitySourceMutex);
        owner.source = gNativePowerActivitySource.source;
        LOG_ALWAYS_FATAL_IF(owner.source.context == nullptr,
                "PMS global native reference absent after nativeInit gate");
        // Exact resident Arc strong-count increment; no Android callback/reentry.
        owner.source.retain(owner.source.context);
    }
    void* failure = owner.source.invoke(owner.source.context, when, eventType, displayId, flags);
    owner.source.complete(failure);
    // The same PMS remains live through logging, CF release and RETURN.
}
void nativePowerUserActivity(int64_t eventTime, int32_t eventType, int32_t displayId) {
    {
        std::lock_guard<std::mutex> lock(gNativePowerActivitySourceMutex);
        if (gNativePowerActivitySource.source.context == nullptr) { return; }
    }
    dispatchPowerUserActivity(eventTime, eventType, displayId, nullptr, notifyNativePowerActivity);
}


static void setPowerBoost(Boost boost, int32_t durationMs) {
    gPowerHalController.setBoost(boost, durationMs);
    SurfaceComposerClient::notifyPowerBoost(static_cast<int32_t>(boost));
}

static bool setPowerMode(Mode mode, bool enabled) {
    android::base::Timer t;
    auto result = gPowerHalController.setMode(mode, enabled);
    if (mode == Mode::INTERACTIVE && t.duration() > 20ms) {
        ALOGD("Excessive delay in setting interactive mode to %s while turning screen %s",
              enabled ? "true" : "false", enabled ? "on" : "off");
    }
    return result.isOk();
}

static std::shared_ptr<ISystemSuspend> gSuspendHal = nullptr;
static sp<ISuspendControlService> gSuspendControl = nullptr;
static sp<system::suspend::internal::ISuspendControlServiceInternal> gSuspendControlInternal =
        nullptr;
static std::shared_ptr<IWakeLock> gSuspendBlocker = nullptr;
static std::mutex gSuspendMutex;

// Assume SystemSuspend HAL is always alive.
// TODO: Force device to restart if SystemSuspend HAL dies.
std::shared_ptr<ISystemSuspend> getSuspendHal() {
    static std::once_flag suspendHalFlag;
    std::call_once(suspendHalFlag, []() {
        const std::string suspendInstance = std::string() + ISystemSuspend::descriptor + "/default";
        gSuspendHal = ISystemSuspend::fromBinder(
                ndk::SpAIBinder(AServiceManager_waitForService(suspendInstance.c_str())));
        assert(gSuspendHal != nullptr);
    });
    return gSuspendHal;
}

sp<ISuspendControlService> getSuspendControl() {
    static std::once_flag suspendControlFlag;
    std::call_once(suspendControlFlag, [](){
        gSuspendControl = waitForService<ISuspendControlService>(String16("suspend_control"));
        LOG_ALWAYS_FATAL_IF(gSuspendControl == nullptr);
    });
    return gSuspendControl;
}

sp<system::suspend::internal::ISuspendControlServiceInternal> getSuspendControlInternal() {
    static std::once_flag suspendControlFlag;
    std::call_once(suspendControlFlag, []() {
        gSuspendControlInternal =
                waitForService<system::suspend::internal::ISuspendControlServiceInternal>(
                        String16("suspend_control_internal"));
        LOG_ALWAYS_FATAL_IF(gSuspendControlInternal == nullptr);
    });
    return gSuspendControlInternal;
}

void enableAutoSuspend() {
    static bool enabled = false;
    if (!enabled) {
        static sp<IBinder> autosuspendClientToken = new BBinder();
        sp<system::suspend::internal::ISuspendControlServiceInternal> suspendControl =
                getSuspendControlInternal();
        suspendControl->enableAutosuspend(autosuspendClientToken, &enabled);
    }

    {
        std::lock_guard<std::mutex> lock(gSuspendMutex);
        if (gSuspendBlocker) {
            gSuspendBlocker->release();
            gSuspendBlocker = nullptr;
        }
    }
}

void disableAutoSuspend() {
    std::lock_guard<std::mutex> lock(gSuspendMutex);
    if (!gSuspendBlocker) {
        std::shared_ptr<ISystemSuspend> suspendHal = getSuspendHal();
        suspendHal->acquireWakeLock(WakeLockType::PARTIAL, "PowerManager.SuspendLockout",
                                    &gSuspendBlocker);
        assert(gSuspendBlocker != nullptr);
    }
}


extern "C" void native_power_manager_init() {
    gPowerHalController.init();
}
extern "C" void native_power_manager_acquire_suspend_blocker(const char* name) {
    acquire_wake_lock(PARTIAL_WAKE_LOCK, name);
}
extern "C" void native_power_manager_release_suspend_blocker(const char* name) {
    release_wake_lock(name);
}
extern "C" void native_power_manager_set_auto_suspend(bool enable) {
    if (enable) {
        android::base::Timer t;
        enableAutoSuspend();
        if (t.duration() > 100ms) {
            ALOGD("Excessive delay in autosuspend_enable() while turning screen off");
        }
    } else {
        android::base::Timer t;
        disableAutoSuspend();
        if (t.duration() > 100ms) {
            ALOGD("Excessive delay in autosuspend_disable() while turning screen on");
        }
    }
}
extern "C" void native_power_manager_set_boost(int32_t boost, int32_t durationMs) {
    setPowerBoost(static_cast<Boost>(boost), durationMs);
}
extern "C" bool native_power_manager_set_mode(int32_t mode, bool enabled) {
    return setPowerMode(static_cast<Mode>(mode), enabled);
}
extern "C" bool native_power_manager_force_suspend() {
    bool retval = false;
    getSuspendControlInternal()->forceSuspend(&retval);
    return retval;
}
} // namespace android
