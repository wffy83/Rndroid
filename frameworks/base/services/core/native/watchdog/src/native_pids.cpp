// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "Watchdog"
#include <android/hidl/manager/1.0/IServiceManager.h>
#include <binder/IServiceManager.h>
#include <log/log.h>
#include <stdint.h>
#include <string.h>

#include <string>

namespace {
constexpr const char* kAidlPrefixes[] = {
    "android.hardware.audio.core.IModule/", "android.hardware.audio.core.IConfig/",
    "android.hardware.biometrics.face.IFace/",
    "android.hardware.biometrics.fingerprint.IFingerprint/",
    "android.hardware.bluetooth.IBluetoothHci/",
    "android.hardware.camera.provider.ICameraProvider/", "android.hardware.gnss.IGnss/",
    "android.hardware.graphics.allocator.IAllocator/",
    "android.hardware.graphics.composer3.IComposer/", "android.hardware.health.IHealth/",
    "android.hardware.input.processor.IInputProcessor/", "android.hardware.light.ILights/",
    "android.hardware.neuralnetworks.IDevice/", "android.hardware.power.IPower/",
    "android.hardware.power.stats.IPowerStats/", "android.hardware.sensors.ISensors/",
    "android.hardware.vibrator.IVibrator/", "android.hardware.vibrator.IVibratorManager/",
    "android.system.suspend.ISystemSuspend/",
};
constexpr const char* kHidlInterfaces[] = {
    "android.hardware.audio@4.0::IDevicesFactory", "android.hardware.audio@5.0::IDevicesFactory",
    "android.hardware.audio@6.0::IDevicesFactory", "android.hardware.audio@7.0::IDevicesFactory",
    "android.hardware.biometrics.face@1.0::IBiometricsFace",
    "android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint",
    "android.hardware.bluetooth@1.0::IBluetoothHci",
    "android.hardware.camera.provider@2.4::ICameraProvider", "android.hardware.gnss@1.0::IGnss",
    "android.hardware.graphics.allocator@2.0::IAllocator",
    "android.hardware.graphics.composer@2.1::IComposer", "android.hardware.health@2.0::IHealth",
    "android.hardware.light@2.0::ILight", "android.hardware.media.c2@1.0::IComponentStore",
    "android.hardware.media.omx@1.0::IOmx", "android.hardware.media.omx@1.0::IOmxStore",
    "android.hardware.neuralnetworks@1.0::IDevice", "android.hardware.power@1.0::IPower",
    "android.hardware.power.stats@1.0::IPowerStats", "android.hardware.sensors@1.0::ISensors",
    "android.hardware.sensors@2.0::ISensors", "android.hardware.sensors@2.1::ISensors",
    "android.hardware.vibrator@1.0::IVibrator", "android.hardware.vr@1.0::IVr",
    "android.system.suspend@1.0::ISystemSuspend",
};


using Emit = void (*)(void*, int32_t);

void AddAidlPids(void* context, Emit emit) {
    const auto manager = android::defaultServiceManager();
    if (manager == nullptr) return;
    const auto infos = manager->getServiceDebugInfo();
    for (const auto& info : infos) {
        for (const char* prefix : kAidlPrefixes) {
            if (info.name.rfind(prefix, 0) == 0) { emit(context, info.pid); break; }
        }
    }
}

void AddHidlPids(void* context, Emit emit) {
    using HidlManager = android::hidl::manager::V1_0::IServiceManager;
    const android::sp<HidlManager> manager = HidlManager::getService();
    if (manager == nullptr) return;
    const auto result = manager->debugDump([&](const auto& infos) {
        for (const auto& info : infos) {
            if (info.pid == static_cast<int32_t>(HidlManager::PidConstant::NO_PID)) continue;
            for (const char* wanted : kHidlInterfaces) {
                if (strcmp(info.interfaceName.c_str(), wanted) == 0) {
                    emit(context, info.pid);
                    break;
                }
            }
        }
    });
    if (!result.isOk()) ALOGW("HIDL manager debugDump failed: %s", result.description().c_str());
}

}  // namespace

extern "C" void native_watchdog_collect_native_pids(void* context, Emit emit) {
    AddAidlPids(context, emit);
    AddHidlPids(context, emit);
}
