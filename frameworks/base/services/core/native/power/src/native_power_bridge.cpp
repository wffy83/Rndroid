// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "NativePowerManagerService"

#include "native_power/native_power_bridge.h"
#include "PowerManagerServiceNative.h"
#include <android-base/properties.h>
#include <binder/IPCThreadState.h>
#include <cutils/trace.h>
#include <log/log_event_list.h>
#include <log/log.h>
#include <InitProperties.sysprop.h>
#include <chrono>
#include <cstdio>
#include <string>
#include <thread>

namespace {
int fail(char* error, size_t capacity, const std::string& message) {
    if (error != nullptr && capacity > 0) {
        std::snprintf(error, capacity, "%s", message.c_str());
    }
    return -1;
}
} // namespace

// Same operations as android.os.Trace's original native carrier; no local enabled-tag cache.
extern "C" void native_power_suspend_blocker_trace_begin(const char* name, int32_t cookie) {
    atrace_async_for_track_begin(ATRACE_TAG_POWER, "SuspendBlockers", name, cookie);
}
extern "C" void native_power_suspend_blocker_trace_end(int32_t cookie) {
    atrace_async_for_track_end(ATRACE_TAG_POWER, "SuspendBlockers", cookie);
}

extern "C" void native_power_wakefulness_trace_begin(int32_t wakefulness) {
    static constexpr const char* names[] = {"reallyGoToSleep", "wakeUp", "nap", "goToSleep"};
    atrace_begin(ATRACE_TAG_POWER, names[wakefulness]);
}
extern "C" void native_power_wakefulness_trace_end() {
    atrace_end(ATRACE_TAG_POWER);
}
extern "C" void native_power_user_activity_trace_begin() {
    atrace_begin(ATRACE_TAG_POWER, "userActivity");
}
extern "C" void native_power_update_state_trace_begin() {
    atrace_begin(ATRACE_TAG_POWER, "updatePowerState");
}
extern "C" void native_power_hal_trace_begin(bool interactive, bool enabled) {
    atrace_begin(ATRACE_TAG_POWER, interactive
            ? (enabled ? "setHalInteractive(true)" : "setHalInteractive(false)")
            : (enabled ? "setHalAutoSuspend(true)" : "setHalAutoSuspend(false)"));
}
extern "C" void native_power_sleep_requested(int32_t cleared) {
    // Original EventLogTags power_sleep_requested and EventLog.writeEvent(int, int).
    android_log_event_list event(2724);
    event << cleared;
    event.write(LOG_ID_EVENTS);
}
extern "C" void native_power_event_log_user_activity_timeout_override(int64_t timeout) {
    // EventLogTags.user_activity_timeout_override is a scalar long, not a one-item list.
    LOG_EVENT_LONG(27391, timeout);
}
extern "C" void native_power_soft_sleep_requested(int64_t saved_time) {
    android_log_event_list event(2731);
    event << saved_time;
    event.write(LOG_ID_EVENTS);
}
extern "C" void native_power_battery_saver_mode(int32_t full_previous, int32_t adaptive_previous,
        int32_t full_current, int32_t adaptive_current, int32_t interactive,
        const char* features, int32_t reason) {
    android_log_event_list event(2739);
    event << full_previous << adaptive_previous << full_current << adaptive_current
          << interactive << features << reason;
    event.write(LOG_ID_EVENTS);
}
extern "C" void native_power_battery_saving_stats(int32_t saver, int32_t interactive,
        int32_t doze, int64_t duration, int32_t drain, int32_t drain_percent,
        int64_t total_duration, int32_t total_drain, int32_t total_drain_percent) {
    android_log_event_list event(27390);
    event << saver << interactive << doze << duration << drain << drain_percent
          << total_duration << total_drain << total_drain_percent;
    event.write(LOG_ID_EVENTS);
}

// Stateless carrier of the original shared PowerManagerService C++ owner. Original void
// operations ignore HAL return codes; setMode returns support/failure as a bool, not an
// invented environment exception. Waiting and fatal/null behavior remain in the owner.
extern "C" void native_power_initialize(NativePowerUserActivitySource source) {
    android::setNativePowerUserActivitySource(source);
    native_power_manager_init();
}
extern "C" int native_power_acquire_suspend_blocker(const char* name, char*, size_t) {
    native_power_manager_acquire_suspend_blocker(name);
    return 0;
}
extern "C" int native_power_release_suspend_blocker(const char* name, char*, size_t) {
    native_power_manager_release_suspend_blocker(name);
    return 0;
}
extern "C" int native_power_set_auto_suspend(bool enabled, char*, size_t) {
    native_power_manager_set_auto_suspend(enabled);
    return 0;
}
extern "C" int native_power_set_boost(int boost, int duration_millis, char*, size_t) {
    native_power_manager_set_boost(boost, duration_millis);
    return 0;
}
extern "C" int native_power_set_mode(int mode, bool enabled, bool* supported, char* error,
                                     size_t error_capacity) {
    if (supported == nullptr) {
        return fail(error, error_capacity, "null mode result");
    }
    *supported = native_power_manager_set_mode(mode, enabled);
    return 0;
}
extern "C" int native_power_force_suspend(bool* suspended, char* error, size_t error_capacity) {
    if (suspended == nullptr) {
        return fail(error, error_capacity, "null force-suspend result");
    }
    *suspended = native_power_manager_force_suspend();
    return 0;
}

extern "C" int64_t native_power_clear_calling_identity() {
    return android::IPCThreadState::self()->clearCallingIdentity();
}

extern "C" void native_power_restore_calling_identity(int64_t token) {
    android::IPCThreadState::self()->restoreCallingIdentity(token);
}

extern "C" int native_power_shutdown_set_action(bool reboot, const char* reason, char* error,
                                                size_t error_capacity) {
    const std::string value = std::string(reboot ? "1" : "0") + (reason == nullptr ? "" : reason);
    return android::base::SetProperty("sys.shutdown.requested", value)
            ? 0
            : fail(error, error_capacity, "failed to set sys.shutdown.requested");
}

extern "C" int native_power_shutdown_set_safe_mode(char* error, size_t error_capacity) {
    return android::base::SetProperty("persist.sys.safemode", "1")
            ? 0
            : fail(error, error_capacity, "failed to set persist.sys.safemode");
}

extern "C" bool native_power_userspace_reboot_supported() {
    return android::base::GetBoolProperty("init.userspace_reboot.is_supported", false);
}

extern "C" int native_power_last_shutdown_reason() {
    const std::string reason = android::base::GetProperty("sys.boot.reason", "");
    if (reason == "shutdown") return 1;
    if (reason == "reboot") return 2;
    if (reason == "shutdown,userrequested") return 3;
    if (reason == "shutdown,thermal") return 4;
    if (reason == "shutdown,battery") return 5;
    if (reason == "shutdown,thermal,battery") return 6;
    return 0;
}

extern "C" int native_power_low_level_reboot(const char* raw_reason, char* error,
                                             size_t error_capacity) {
    // PMS's Rust owner has normalized the reason using its same live sQuiescent.
    const std::string reason = raw_reason == nullptr ? "" : raw_reason;
    if (!android::base::SetProperty("sys.powerctl", "reboot," + reason)) {
        return fail(error, error_capacity, "failed to set reboot sys.powerctl");
    }
    std::this_thread::sleep_for(std::chrono::seconds(20));
    return fail(error, error_capacity, "unexpected return from low-level reboot");
}

extern "C" bool native_power_userspace_reboot_in_progress() {
    return android::sysprop::InitProperties::userspace_reboot_in_progress().value_or(false);
}

extern "C" int native_power_low_level_shutdown(const char* reason, char* error,
                                               size_t error_capacity) {
    const std::string value = std::string("shutdown,") + (reason == nullptr ? "" : reason);
    return android::base::SetProperty("sys.powerctl", value)
            ? 0
            : fail(error, error_capacity, "failed to set shutdown sys.powerctl");
}
