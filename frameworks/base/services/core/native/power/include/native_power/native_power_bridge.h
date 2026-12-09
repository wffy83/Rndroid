// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstddef>
#include <cstdint>
#include "PowerManagerServiceNative.h"

extern "C" {

void native_power_suspend_blocker_trace_begin(const char* name, int32_t cookie);
void native_power_suspend_blocker_trace_end(int32_t cookie);
void native_power_wakefulness_trace_begin(int32_t wakefulness);
void native_power_wakefulness_trace_end();
void native_power_update_state_trace_begin();
void native_power_sleep_requested(int32_t cleared);
void native_power_soft_sleep_requested(int64_t saved_time);
void native_power_battery_saver_mode(int32_t full_previous, int32_t adaptive_previous,
                                     int32_t full_current, int32_t adaptive_current,
                                     int32_t interactive, const char* features, int32_t reason);
void native_power_battery_saving_stats(int32_t saver, int32_t interactive, int32_t doze,
                                       int64_t duration, int32_t drain, int32_t drain_percent,
                                       int64_t total_duration, int32_t total_drain,
                                       int32_t total_drain_percent);

void native_power_initialize(NativePowerUserActivitySource source);
int native_power_acquire_suspend_blocker(const char* name, char* error, size_t error_capacity);
int native_power_release_suspend_blocker(const char* name, char* error, size_t error_capacity);
int native_power_set_auto_suspend(bool enabled, char* error, size_t error_capacity);
int native_power_set_boost(int boost, int duration_millis, char* error, size_t error_capacity);
int native_power_set_mode(int mode, bool enabled, bool* supported, char* error,
                          size_t error_capacity);
int native_power_force_suspend(bool* suspended, char* error, size_t error_capacity);
int64_t native_power_clear_calling_identity();
void native_power_restore_calling_identity(int64_t token);
int native_power_shutdown_set_action(bool reboot, const char* reason, char* error,
                                     size_t error_capacity);
int native_power_shutdown_set_safe_mode(char* error, size_t error_capacity);
bool native_power_userspace_reboot_supported();
bool native_power_userspace_reboot_in_progress();
int native_power_last_shutdown_reason();
int native_power_low_level_reboot(const char* reason, char* error, size_t error_capacity);
int native_power_low_level_shutdown(const char* reason, char* error, size_t error_capacity);
}
