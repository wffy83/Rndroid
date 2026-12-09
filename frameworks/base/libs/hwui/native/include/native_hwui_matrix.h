// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once

#include <cstdint>

extern "C" {
// API: M:android.graphics.Matrix#reset()
__attribute__((visibility("default"))) void native_graphics_matrix_reset(uintptr_t value);
// ABI-INTEROP: SkMatrixGlue::set
__attribute__((visibility("default"))) void native_graphics_matrix_set(uintptr_t value, uintptr_t source);
// ABI-INTEROP: SkMatrixGlue::preConcat
__attribute__((visibility("default"))) void native_graphics_matrix_pre_concat(uintptr_t value, uintptr_t source);
// ABI-INTEROP: SkMatrixGlue::postConcat
__attribute__((visibility("default"))) void native_graphics_matrix_post_concat(uintptr_t value, uintptr_t source);
// ABI-INTEROP: SkMatrixGlue::invert
__attribute__((visibility("default"))) bool native_graphics_matrix_invert(uintptr_t value, uintptr_t destination);
// ABI-INTEROP: SkMatrixGlue::equals
__attribute__((visibility("default"))) bool native_graphics_matrix_equals(uintptr_t value, uintptr_t other);
// ABI-INTEROP: SkMatrixGlue::isIdentity
__attribute__((visibility("default"))) bool native_graphics_matrix_is_identity(uintptr_t handle);
// ABI-INTEROP: SkMatrixGlue::create
__attribute__((visibility("default"))) uintptr_t native_graphics_matrix_create_copy(uintptr_t source);
// ABI-INTEROP: SkMatrixGlue::postTranslate
__attribute__((visibility("default"))) void native_graphics_matrix_post_translate(
        uintptr_t handle, float dx, float dy);
// API: M:android.graphics.Matrix#setTranslate(float,float)
__attribute__((visibility("default"))) void native_graphics_matrix_set_translate(
        uintptr_t handle, float dx, float dy);
// ABI-INTEROP: SkMatrixGlue::setRectToRect
__attribute__((visibility("default"))) bool native_graphics_matrix_set_rect_to_rect(
        uintptr_t handle, const float* src, const float* dst, int32_t scale_to_fit);
// API: M:android.graphics.Matrix#setScale(float,float)
__attribute__((visibility("default"))) void native_graphics_matrix_set_scale(
        uintptr_t handle, float sx, float sy);
// API: M:android.graphics.Matrix#setScale(float,float,float,float)
__attribute__((visibility("default"))) void native_graphics_matrix_set_scale_pivot(
        uintptr_t handle, float sx, float sy, float px, float py);
// ABI-INTEROP: SkMatrixGlue::setRotate__FFF
__attribute__((visibility("default"))) void native_graphics_matrix_set_rotate_pivot(
        uintptr_t handle, float degrees, float px, float py);
// ABI-INTEROP: SkMatrixGlue::setRotate__F
__attribute__((visibility("default"))) void native_graphics_matrix_set_rotate(
        uintptr_t handle, float degrees);
// API: M:android.graphics.Matrix#postScale(float,float,float,float)
__attribute__((visibility("default"))) void native_graphics_matrix_post_scale_pivot(
        uintptr_t handle, float sx, float sy, float px, float py);
// API: M:android.graphics.Matrix#getValues(float[])
__attribute__((visibility("default"))) void native_graphics_matrix_get_values(
        uintptr_t handle, float* values);
// API: M:android.graphics.Matrix#setValues(float[])
__attribute__((visibility("default"))) void native_graphics_matrix_set_values(
        uintptr_t handle, const float* values);
// API: M:android.graphics.Matrix#mapRect(android.graphics.RectF)
__attribute__((visibility("default"))) bool native_graphics_matrix_map_rect(
        uintptr_t handle, float* values);
// ABI-INTEROP: SkMatrixGlue::mapPoints
__attribute__((visibility("default"))) void native_graphics_matrix_map_points(uintptr_t handle, float* points, int32_t count);
}
