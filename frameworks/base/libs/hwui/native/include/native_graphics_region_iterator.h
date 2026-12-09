// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdint.h>

extern "C" {
// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
__attribute__((visibility("default"))) void* native_graphics_region_iterator_create(
        const void* borrowed_region);
// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
__attribute__((visibility("default"))) void native_graphics_region_iterator_destroy(
        void* owned_iterator);
// API: M:android.graphics.RegionIterator#next(android.graphics.Rect)
__attribute__((visibility("default"))) bool native_graphics_region_iterator_next(
        void* iterator, int32_t* out_rect4);
}
