// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stddef.h>
#include <stdint.h>

// Exact synchronous value input for the separately authorized original
// SurfaceControl.Transaction.setInputWindowInfo operation. No standalone handle API.
struct NativeInputWindowInfo {
    const uint8_t* name;
    size_t name_length;
    bool name_present;
    const uint8_t* package_name;
    size_t package_name_length;
    bool package_name_present;
    int64_t dispatching_timeout_millis;
    int32_t frame[4];
    int32_t surface_inset;
    float scale_factor;
    int32_t layout_params_flags;
    int32_t layout_params_type;
    int32_t input_config;
    int32_t touch_occlusion_mode;
    int32_t owner_pid;
    int32_t owner_uid;
    int32_t display_id;
    bool replace_touchable_region_with_crop;
    void* token;
    void* window_token;
    void* focus_transfer_target;
    const int32_t (*touchable_rectangles)[4];
    size_t touchable_rectangle_count;
    bool application_present;
    void* application_token;
    const uint8_t* application_name;
    size_t application_name_length;
    bool application_name_present;
    int64_t application_dispatching_timeout_millis;
    void* crop_surface;
};
