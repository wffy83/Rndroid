// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <log/log_event_list.h>
#include <statslog.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {
constexpr int32_t kWatchdogEventTag = 2802;

std::string copyString(const uint8_t* data, size_t len) {
    if (data == nullptr || len == 0) return {};
    return std::string(reinterpret_cast<const char*>(data), len);
}
} // namespace

extern "C" void native_watchdog_log_half_stats() {
    (void)::android::util::stats_write(::android::util::SYSTEM_SERVER_PRE_WATCHDOG_OCCURRED);
}

extern "C" void native_watchdog_log_full_event_and_stats(const uint8_t* subject, size_t len) {
    const std::string text = copyString(subject, len);
    android_log_event_list event(kWatchdogEventTag);
    event << text;
    event.write(LOG_ID_EVENTS);
    (void)::android::util::stats_write(::android::util::SYSTEM_SERVER_WATCHDOG_OCCURRED,
                                       text.c_str());
}
