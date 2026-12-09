// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <cstdint>
extern "C" {
// ABI-INTEROP: Region_createFromParcel
__attribute__((visibility("default"))) void* native_graphics_region_create_from_parcel(
        const void* parcel);
// ABI-INTEROP: Region_writeToParcel
__attribute__((visibility("default"))) bool native_graphics_region_write_to_parcel(
        const void* region, void* parcel);
// ABI-INTEROP: Region_op0
__attribute__((visibility("default"))) bool native_graphics_region_op_rect(void* region,
        int32_t left, int32_t top, int32_t right, int32_t bottom, int32_t operation);
// ABI-INTEROP: Region_op2
__attribute__((visibility("default"))) bool native_graphics_region_op_region(void* region,
        const void* other, int32_t operation);
// ABI-INTEROP: Region_translate
__attribute__((visibility("default"))) void native_graphics_region_translate(void* region, int32_t x, int32_t y);
// ABI-INTEROP: Region_scale
__attribute__((visibility("default"))) void native_graphics_region_scale(void* region, float scale);
// API: M:android.graphics.Region#isEmpty()
__attribute__((visibility("default"))) bool native_graphics_region_is_empty(const void* region);
// ABI-INTEROP: Region_contains
__attribute__((visibility("default"))) bool native_graphics_region_contains(const void* region, int32_t x, int32_t y);
// API: M:java.lang.Object#equals(Object)
__attribute__((visibility("default"))) bool native_graphics_region_equals(
        const void* region, const void* other_region);
}
