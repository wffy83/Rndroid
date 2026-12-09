// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <cutils/properties.h>
#include <log/log_event_list.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {
constexpr int kBatteryLevelTag = 2722;
constexpr int kBatteryStatusTag = 2723;
constexpr int kBatteryDischargeTag = 2730;
constexpr int kSysuiMultiActionTag = 524292;

constexpr int32_t kCategoryTag = 757;
constexpr int32_t kTypeTag = 758;
constexpr int32_t kActionCharge = 1417;
constexpr int32_t kLevelStartTag = 1418;
constexpr int32_t kLevelEndTag = 1419;
constexpr int32_t kDurationTag = 1420;
constexpr int32_t kPlugTypeTag = 1421;
constexpr int32_t kTypeAction = 4;
constexpr int32_t kTypeDismiss = 5;
} // namespace

extern "C" void native_battery_log_level(int32_t level, int32_t voltage, int32_t temperature) {
    android_log_event_list event(kBatteryLevelTag);
    event << level << voltage << temperature;
    event.write();
}

extern "C" void native_battery_log_status(int32_t status, int32_t health, bool present,
                                          int32_t plug_type, const uint8_t* technology,
                                          size_t technology_size) {
    const std::string technology_string(technology == nullptr
                                                ? ""
                                                : reinterpret_cast<const char*>(technology),
                                        technology == nullptr ? 0 : technology_size);
    android_log_event_list event(kBatteryStatusTag);
    event << status << health << present << plug_type << technology_string;
    event.write();

    const std::string status_string = std::to_string(status);
    const std::string plug_string = std::to_string(plug_type);
    property_set("debug.tracing.battery_status", status_string.c_str());
    property_set("debug.tracing.plug_type", plug_string.c_str());
}

extern "C" void native_battery_log_discharge(int64_t duration, int32_t start_level,
                                             int32_t end_level) {
    android_log_event_list event(kBatteryDischargeTag);
    event << duration << start_level << end_level;
    event.write();
}

extern "C" void native_battery_log_charge_start(int32_t plug_type, int32_t level) {
    // This is the exact sorted LogMaker serialization used by MetricsLogger for ACTION_CHARGE.
    android_log_event_list event(kSysuiMultiActionTag);
    event << kCategoryTag << kActionCharge << kTypeTag << kTypeAction << kLevelStartTag << level
          << kPlugTypeTag << plug_type;
    event.write();
}

extern "C" void native_battery_log_charge_end(int32_t plug_type, int64_t duration,
                                              int32_t start_level, int32_t end_level) {
    // This narrow record reuses liblog's shared event encoder; it is not a second LogMaker owner.
    android_log_event_list event(kSysuiMultiActionTag);
    event << kCategoryTag << kActionCharge << kTypeTag << kTypeDismiss << kLevelStartTag
          << start_level << kLevelEndTag << end_level << kDurationTag << duration << kPlugTypeTag
          << plug_type;
    event.write();
}
