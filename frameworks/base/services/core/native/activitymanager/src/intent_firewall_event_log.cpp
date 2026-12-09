// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <log/log_event_list.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {

constexpr int32_t kIntentFirewallMatchedTag = 51400;
constexpr int32_t kServiceCrashedTooMuchTag = 30034;
constexpr int32_t kUidRunningTag = 30052;
constexpr int32_t kUidStoppedTag = 30053;

struct NativeStringSlice {
    const uint8_t* data;
    size_t len;
    uint8_t present;
};

std::string eventString(NativeStringSlice value) {
    if (value.present == 0) {
        return "NULL";
    }
    return std::string(reinterpret_cast<const char*>(value.data), value.len);
}

}  // namespace

extern "C" void native_activity_manager_log_boot_progress_ams_ready(int64_t uptime_ms) {
    // EventLogTags 3040 / EventLog.writeEvent(int, long), as in eventlog_helper.h.
    android_log_event_list event(3040);
    event << uptime_ms;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_meminfo(int64_t cached, int64_t free,
        int64_t zram, int64_t kernel, int64_t native_pss) {
    // EventLogTags.logtags: am_meminfo, five LONG byte counts in the original order.
    android_log_event_list event(30046);
    event << cached << free << zram << kernel << native_pss;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_pre_boot(int32_t user_id,
        const uint8_t* package, size_t package_len) {
    android_log_event_list event(30045);
    event << user_id << std::string(reinterpret_cast<const char*>(package), package_len);
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_uid_running(int32_t uid) {
    android_log_event_list event(kUidRunningTag);
    event << uid;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_uid_stopped(int32_t uid) {
    android_log_event_list event(kUidStoppedTag);
    event << uid;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_ifw_intent(
        int32_t intent_type, NativeStringSlice component, int32_t caller_uid,
        int32_t package_count, NativeStringSlice packages, NativeStringSlice action,
        NativeStringSlice mime_type, NativeStringSlice uri, int32_t flags) {
    android_log_event_list event(kIntentFirewallMatchedTag);
    event << intent_type << eventString(component) << caller_uid << package_count
          << eventString(packages) << eventString(action) << eventString(mime_type)
          << eventString(uri) << flags;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_service_crashed_too_much(
        int32_t user_id, int32_t crash_count, const uint8_t* component,
        size_t component_len, int32_t pid) {
    android_log_event_list event(kServiceCrashedTooMuchTag);
    event << user_id << crash_count
          << std::string(reinterpret_cast<const char*>(component), component_len) << pid;
    event.write(LOG_ID_EVENTS);
}

extern "C" void native_activity_manager_log_user_broadcast(
        int32_t user_id, const uint8_t* action, size_t action_len) {
    // com/android/server/am/EventLogTags.logtags: uc_send_user_broadcast.
    android_log_event_list event(30081);
    event << user_id << std::string(reinterpret_cast<const char*>(action), action_len);
    event.write(LOG_ID_EVENTS);
}
