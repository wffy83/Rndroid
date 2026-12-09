// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdint.h>

struct NativeResourceSizeConfiguration {
    int32_t smallest_width_dp;
    int32_t width_dp;
    int32_t height_dp;
    int32_t screen_layout;
    int32_t ui_mode;
};

// Caller holds the original AssetManager monitor/native mutex. Synchronous callback
// pointers do not escape; false is the original native nullable query result.
extern "C" bool native_resource_manager_size_configurations(const void* manager,
        void (*receive)(void*, const NativeResourceSizeConfiguration*), void* context);
