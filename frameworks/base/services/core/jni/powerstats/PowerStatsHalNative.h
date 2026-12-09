/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Synchronous, borrowed views of the original PowerStats HAL 1.0 conversion results.
// The receiver copies data during the callback; no C++ allocation or object ABI crosses it.
// Names are terminated strings, matching the former NewStringUTF input boundary.
typedef struct { uint32_t id; const char* name; } native_power_stats_state;
typedef struct {
    uint32_t id;
    const char* name;
    bool states_present;
    const native_power_stats_state* states;
    size_t state_count;
} native_power_stats_entity;
typedef struct {
    uint32_t id;
    uint64_t total_time_ms;
    uint64_t entry_count;
    uint64_t last_entry_ms;
} native_power_stats_residency;
typedef struct {
    uint32_t id;
    const native_power_stats_residency* states;
    size_t state_count;
} native_power_stats_residency_result;
typedef struct { uint32_t id; const char* name; const char* subsystem; } native_power_stats_channel;
typedef struct { uint32_t id; uint64_t timestamp_ms; uint64_t energy_uws; } native_power_stats_energy;

#ifdef __cplusplus
extern "C" {
#endif
bool native_power_stats_hidl_init(void);
void native_power_stats_hidl_entities(void* context,
        void (*result)(void*, bool present, const native_power_stats_entity*, size_t));
void native_power_stats_hidl_residency(const int32_t* ids, size_t count, void* context,
        void (*result)(void*, bool present, const native_power_stats_residency_result*, size_t));
void native_power_stats_hidl_channels(void* context,
        void (*result)(void*, bool present, const native_power_stats_channel*, size_t));
void native_power_stats_hidl_energy(const int32_t* ids, size_t count, void* context,
        void (*result)(void*, bool present, const native_power_stats_energy*, size_t));
#ifdef __cplusplus
}
#endif
