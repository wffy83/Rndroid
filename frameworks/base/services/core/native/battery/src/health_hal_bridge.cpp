// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <aidl/android/hardware/health/BnHealthInfoCallback.h>
#include <aidl/android/hardware/health/IHealth.h>
#include <android/binder_manager.h>
#include <android/binder_status.h>
#include <android/hardware/health/2.0/IHealth.h>
#include <android/hardware/health/2.1/IHealthInfoCallback.h>
#include <android/hardware/health/translate-ndk.h>
#include <android/hidl/manager/1.0/IServiceNotification.h>
#include <android/hidl/manager/1.1/IServiceManager.h>
#include <android/log.h>

#include <cstddef>
#include <memory>
#include <utility>

using AidlHealth = aidl::android::hardware::health::IHealth;
using AidlHealthCallback = aidl::android::hardware::health::BnHealthInfoCallback;
using AidlHealthInfo = aidl::android::hardware::health::HealthInfo;
using HidlHealth = android::hardware::health::V2_0::IHealth;
using HidlHealthCallback = android::hardware::health::V2_1::IHealthInfoCallback;
using HidlHealthInfo20 = android::hardware::health::V2_0::HealthInfo;
using HidlHealthInfo21 = android::hardware::health::V2_1::HealthInfo;
using HidlResult = android::hardware::health::V2_0::Result;
using HidlNotification = android::hidl::manager::V1_0::IServiceNotification;
using HidlServiceManager = android::hidl::manager::V1_1::IServiceManager;

namespace {
constexpr char kAidlServiceName[] = "android.hardware.health.IHealth/default";
constexpr char kHidlInstanceName[] = "default";
constexpr char kTag[] = "NativeBatteryService";

enum class Backend : int32_t {
    kAidl = 1,
    kHidl = 2,
};

enum NativeStatus : int32_t {
    kOk = 0,
    kRemoteException = 1,
    kRejected = 2,
    kFatalException = 3,
};

struct NativeHealthInfo {
    bool charger_ac_online;
    bool charger_usb_online;
    bool charger_wireless_online;
    bool charger_dock_online;
    int32_t max_charging_current_microamps;
    int32_t max_charging_voltage_microvolts;
    int32_t battery_status;
    int32_t battery_health;
    bool battery_present;
    int32_t battery_level;
    int32_t battery_voltage_millivolts;
    int32_t battery_temperature_tenths_celsius;
    int32_t battery_current_microamps;
    int32_t battery_cycle_count;
    int32_t battery_full_charge_uah;
    int32_t battery_charge_counter_uah;
    int64_t battery_charge_time_to_full_seconds;
    int32_t battery_capacity_level;
    int32_t charging_state;
    const uint8_t* battery_technology;
    size_t battery_technology_size;
};

struct Callbacks {
    void* context;
    void (*health_info_changed)(void*, const NativeHealthInfo*);
    void (*schedule_registration)(void*, void*);
    void (*release_context)(void*);
};

struct ServiceHandle {
    Backend backend;
    std::shared_ptr<AidlHealth> aidl;
    android::sp<HidlHealth> hidl;
};

class CallbackContext final {
public:
    explicit CallbackContext(Callbacks callbacks) : callbacks_(callbacks) {}
    ~CallbackContext() { callbacks_.release_context(callbacks_.context); }

    void healthInfoChanged(const AidlHealthInfo& info) const {
        const auto& technology = info.batteryTechnology;
        const NativeHealthInfo projected{
                info.chargerAcOnline,
                info.chargerUsbOnline,
                info.chargerWirelessOnline,
                info.chargerDockOnline,
                info.maxChargingCurrentMicroamps,
                info.maxChargingVoltageMicrovolts,
                static_cast<int32_t>(info.batteryStatus),
                static_cast<int32_t>(info.batteryHealth),
                info.batteryPresent,
                info.batteryLevel,
                info.batteryVoltageMillivolts,
                info.batteryTemperatureTenthsCelsius,
                info.batteryCurrentMicroamps,
                info.batteryCycleCount,
                info.batteryFullChargeUah,
                info.batteryChargeCounterUah,
                info.batteryChargeTimeToFullNowSeconds,
                static_cast<int32_t>(info.batteryCapacityLevel),
                static_cast<int32_t>(info.chargingState),
                reinterpret_cast<const uint8_t*>(technology.data()),
                technology.size(),
        };
        callbacks_.health_info_changed(callbacks_.context, &projected);
    }

    void scheduleRegistration(ServiceHandle* service) const {
        callbacks_.schedule_registration(callbacks_.context, service);
    }

private:
    Callbacks callbacks_;
};

class AidlCallback final : public AidlHealthCallback {
public:
    explicit AidlCallback(std::shared_ptr<CallbackContext> context)
          : context_(std::move(context)) {}

    ndk::ScopedAStatus healthInfoChanged(const AidlHealthInfo& info) override {
        context_->healthInfoChanged(info);
        return ndk::ScopedAStatus::ok();
    }

private:
    std::shared_ptr<CallbackContext> context_;
};

class HidlCallback final : public HidlHealthCallback {
public:
    explicit HidlCallback(std::shared_ptr<CallbackContext> context)
          : context_(std::move(context)) {}

    android::hardware::Return<void> healthInfoChanged(const HidlHealthInfo20& info) override {
        HidlHealthInfo21 latest{};
        latest.legacy = info;
        latest.batteryCapacityLevel =
                android::hardware::health::V2_1::BatteryCapacityLevel::UNSUPPORTED;
        latest.batteryChargeTimeToFullNowSeconds =
                static_cast<int64_t>(android::hardware::health::V2_1::Constants::
                                             BATTERY_CHARGE_TIME_TO_FULL_NOW_SECONDS_UNSUPPORTED);
        forward(latest);
        return android::hardware::Void();
    }

    android::hardware::Return<void> healthInfoChanged_2_1(const HidlHealthInfo21& info) override {
        forward(info);
        return android::hardware::Void();
    }

private:
    void forward(const HidlHealthInfo21& info) {
        AidlHealthInfo translated;
        if (!android::h2a::translate(info, &translated)) {
            __android_log_print(ANDROID_LOG_ERROR, kTag, "cannot translate Health HIDL callback");
            return;
        }
        context_->healthInfoChanged(translated);
    }

    std::shared_ptr<CallbackContext> context_;
};

struct ContextHandle {
    std::shared_ptr<CallbackContext> context;
};

struct CallbackHandle {
    std::shared_ptr<AidlCallback> aidl;
    android::sp<HidlCallback> hidl;
};

class HidlRegistrationCallback final : public HidlNotification {
public:
    explicit HidlRegistrationCallback(std::shared_ptr<CallbackContext> context)
          : context_(std::move(context)) {}

    android::hardware::Return<void> onRegistration(const android::hardware::hidl_string& fq_name,
                                                   const android::hardware::hidl_string& name,
                                                   bool) override {
        if (fq_name != HidlHealth::descriptor || name != kHidlInstanceName) {
            return android::hardware::Void();
        }
        auto service = HidlHealth::getService(kHidlInstanceName, true);
        if (service == nullptr) {
            __android_log_print(ANDROID_LOG_ERROR, kTag,
                                "cannot get newly registered Health HIDL service");
            return android::hardware::Void();
        }
        context_->scheduleRegistration(
                new ServiceHandle{Backend::kHidl, nullptr, std::move(service)});
        return android::hardware::Void();
    }

private:
    std::shared_ptr<CallbackContext> context_;
};

struct NotificationHandle {
    Backend backend;
    std::shared_ptr<CallbackContext> context;
    AServiceManager_NotificationRegistration* aidl = nullptr;
    android::sp<HidlServiceManager> hidl_manager;
    android::sp<HidlRegistrationCallback> hidl_callback;
};

void aidlServiceRegistered(const char*, AIBinder* binder, void* cookie) {
    auto* notification = static_cast<NotificationHandle*>(cookie);
    notification->context->scheduleRegistration(
            new ServiceHandle{Backend::kAidl, AidlHealth::fromBinder(ndk::SpAIBinder(binder)),
                              nullptr});
}

NativeStatus aidlStatus(const ndk::ScopedAStatus& status, const char* operation) {
    if (status.isOk()) return kOk;
    __android_log_print(ANDROID_LOG_WARN, kTag, "%s: %s", operation,
                        status.getDescription().c_str());
    return status.getExceptionCode() == EX_TRANSACTION_FAILED ? kRemoteException : kFatalException;
}

template <typename T>
NativeStatus hidlStatus(const android::hardware::Return<T>& result, bool reject_non_success,
                        const char* operation) {
    if (!result.isOk()) {
        __android_log_print(ANDROID_LOG_WARN, kTag, "%s: %s", operation,
                            result.description().c_str());
        return kRemoteException;
    }
    if (reject_non_success && static_cast<HidlResult>(result) != HidlResult::SUCCESS) {
        __android_log_print(ANDROID_LOG_WARN, kTag, "%s: HAL rejected request", operation);
        return kRejected;
    }
    return kOk;
}
} // namespace

extern "C" void* native_battery_health_context_create(Callbacks callbacks) {
    if (callbacks.health_info_changed == nullptr || callbacks.schedule_registration == nullptr ||
        callbacks.release_context == nullptr) {
        if (callbacks.release_context != nullptr) callbacks.release_context(callbacks.context);
        return nullptr;
    }
    return new ContextHandle{std::make_shared<CallbackContext>(callbacks)};
}

extern "C" void native_battery_health_context_release(void* raw) {
    delete static_cast<ContextHandle*>(raw);
}

extern "C" void* native_battery_health_callback_create(void* raw_context) {
    auto* context = static_cast<ContextHandle*>(raw_context);
    if (context == nullptr) return nullptr;
    return new CallbackHandle{ndk::SharedRefBase::make<AidlCallback>(context->context),
                              new HidlCallback(context->context)};
}

extern "C" void native_battery_health_callback_release(void* raw) {
    delete static_cast<CallbackHandle*>(raw);
}

extern "C" void* native_battery_health_wait_for_service(int32_t* out_backend) {
    if (AServiceManager_isDeclared(kAidlServiceName)) {
        ndk::SpAIBinder binder(AServiceManager_waitForService(kAidlServiceName));
        if (binder.get() == nullptr) return nullptr;
        auto service = AidlHealth::fromBinder(binder);
        if (service == nullptr) return nullptr;
        if (out_backend != nullptr) *out_backend = static_cast<int32_t>(Backend::kAidl);
        return new ServiceHandle{Backend::kAidl, std::move(service), nullptr};
    }
    auto service = HidlHealth::getService(kHidlInstanceName, true);
    if (service == nullptr) return nullptr;
    if (out_backend != nullptr) *out_backend = static_cast<int32_t>(Backend::kHidl);
    return new ServiceHandle{Backend::kHidl, nullptr, std::move(service)};
}

extern "C" void native_battery_health_service_release(void* raw) {
    delete static_cast<ServiceHandle*>(raw);
}

extern "C" bool native_battery_health_service_same(void* raw_left, void* raw_right) {
    auto* left = static_cast<ServiceHandle*>(raw_left);
    auto* right = static_cast<ServiceHandle*>(raw_right);
    if (left == nullptr || right == nullptr || left->backend != right->backend) return false;
    if (left->backend == Backend::kAidl) {
        return left->aidl != nullptr && right->aidl != nullptr &&
                left->aidl->asBinder() == right->aidl->asBinder();
    }
    return left->hidl != nullptr && right->hidl != nullptr && left->hidl == right->hidl;
}

extern "C" int32_t native_battery_health_register(void* raw_service, void* raw_callback) {
    auto* service = static_cast<ServiceHandle*>(raw_service);
    auto* callback = static_cast<CallbackHandle*>(raw_callback);
    if (service == nullptr || callback == nullptr) return kFatalException;
    if (service->backend == Backend::kAidl) {
        if (service->aidl == nullptr || callback->aidl == nullptr) return kFatalException;
        return aidlStatus(service->aidl->registerCallback(callback->aidl),
                          "cannot register Health AIDL callback");
    }
    if (service->hidl == nullptr || callback->hidl == nullptr) return kFatalException;
    return hidlStatus(service->hidl->registerCallback(callback->hidl), true,
                      "cannot register Health HIDL callback");
}

extern "C" int32_t native_battery_health_unregister(void* raw_service, void* raw_callback) {
    auto* service = static_cast<ServiceHandle*>(raw_service);
    auto* callback = static_cast<CallbackHandle*>(raw_callback);
    if (service == nullptr || callback == nullptr) return kFatalException;
    if (service->backend == Backend::kAidl) {
        if (service->aidl == nullptr || callback->aidl == nullptr) return kFatalException;
        return aidlStatus(service->aidl->unregisterCallback(callback->aidl),
                          "cannot unregister Health AIDL callback");
    }
    if (service->hidl == nullptr || callback->hidl == nullptr) return kFatalException;
    return hidlStatus(service->hidl->unregisterCallback(callback->hidl), true,
                      "cannot unregister Health HIDL callback");
}

extern "C" int32_t native_battery_health_update(void* raw_service) {
    auto* service = static_cast<ServiceHandle*>(raw_service);
    if (service == nullptr) return kFatalException;
    if (service->backend == Backend::kAidl) {
        if (service->aidl == nullptr) return kFatalException;
        return aidlStatus(service->aidl->update(), "cannot update Health AIDL service");
    }
    if (service->hidl == nullptr) return kFatalException;
    return hidlStatus(service->hidl->update(), false, "cannot update Health HIDL service");
}

extern "C" void* native_battery_health_notifications_register(void* raw_context, int32_t backend) {
    auto* context = static_cast<ContextHandle*>(raw_context);
    if (context == nullptr) return nullptr;
    auto notification = std::make_unique<NotificationHandle>();
    notification->backend = static_cast<Backend>(backend);
    notification->context = context->context;
    if (notification->backend == Backend::kAidl) {
        notification->aidl = AServiceManager_registerForServiceNotifications(kAidlServiceName,
                                                                             aidlServiceRegistered,
                                                                             notification.get());
        if (notification->aidl == nullptr) return nullptr;
    } else if (notification->backend == Backend::kHidl) {
        notification->hidl_manager = HidlServiceManager::getService();
        if (notification->hidl_manager == nullptr) return nullptr;
        notification->hidl_callback = new HidlRegistrationCallback(context->context);
        auto registered =
                notification->hidl_manager->registerForNotifications(HidlHealth::descriptor,
                                                                     kHidlInstanceName,
                                                                     notification->hidl_callback);
        if (!registered.isOk() || !static_cast<bool>(registered)) return nullptr;
    } else {
        return nullptr;
    }
    return notification.release();
}

extern "C" void native_battery_health_notifications_release(void* raw) {
    std::unique_ptr<NotificationHandle> notification(static_cast<NotificationHandle*>(raw));
    if (notification == nullptr) return;
    if (notification->backend == Backend::kAidl && notification->aidl != nullptr) {
        AServiceManager_NotificationRegistration_delete(notification->aidl);
        notification->aidl = nullptr;
    } else if (notification->backend == Backend::kHidl && notification->hidl_manager != nullptr &&
               notification->hidl_callback != nullptr) {
        auto unregistered =
                notification->hidl_manager->unregisterForNotifications(HidlHealth::descriptor,
                                                                       kHidlInstanceName,
                                                                       notification->hidl_callback);
        if (!unregistered.isOk() || !static_cast<bool>(unregistered)) {
            __android_log_print(ANDROID_LOG_WARN, kTag,
                                "cannot unregister Health HIDL service notification");
        }
    }
}
