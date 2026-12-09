// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// The android.graphics.Matrix nativeCreate(0) identity allocation, exposed
// from the existing shared HWUI/Skia owner without a second Skia image.

#include <SkMatrix.h>
#include <cstdint>
#include "include/native_hwui_matrix.h"

// API: M:android.graphics.Matrix#reset()
extern "C" void native_graphics_matrix_reset(uintptr_t value) {
    reinterpret_cast<SkMatrix*>(value)->reset();
}

// ABI-INTEROP: SkMatrixGlue::set
extern "C" void native_graphics_matrix_set(uintptr_t value, uintptr_t source) {
    *reinterpret_cast<SkMatrix*>(value) = *reinterpret_cast<const SkMatrix*>(source);
}
// ABI-INTEROP: SkMatrixGlue::preConcat
extern "C" void native_graphics_matrix_pre_concat(uintptr_t value, uintptr_t source) {
    reinterpret_cast<SkMatrix*>(value)->preConcat(*reinterpret_cast<const SkMatrix*>(source));
}
// ABI-INTEROP: SkMatrixGlue::equals
extern "C" bool native_graphics_matrix_equals(uintptr_t value, uintptr_t other) {
    return *reinterpret_cast<const SkMatrix*>(value) == *reinterpret_cast<const SkMatrix*>(other);
}

// ABI-INTEROP: SkMatrixGlue::isIdentity
extern "C" bool native_graphics_matrix_is_identity(uintptr_t handle) {
    return reinterpret_cast<const SkMatrix*>(handle)->isIdentity();
}

extern "C" __attribute__((visibility("default"))) uintptr_t
native_graphics_matrix_create_identity() {
    auto* matrix = new SkMatrix();
    matrix->reset();
    return reinterpret_cast<uintptr_t>(matrix);
}

// ABI-INTEROP: SkMatrixGlue::create
extern "C" uintptr_t native_graphics_matrix_create_copy(uintptr_t source) {
    auto* matrix = new SkMatrix();
    if (source) *matrix = *reinterpret_cast<const SkMatrix*>(source);
    else matrix->reset();
    return reinterpret_cast<uintptr_t>(matrix);
}

extern "C" __attribute__((visibility("default"))) void
native_graphics_matrix_destroy(uintptr_t handle) {
    delete reinterpret_cast<SkMatrix*>(handle);
}

// API: M:android.graphics.Matrix#setTranslate(float,float)
extern "C" void native_graphics_matrix_set_translate(uintptr_t handle, float dx, float dy) {
    reinterpret_cast<SkMatrix*>(handle)->setTranslate(dx, dy);
}

// ABI-INTEROP: SkMatrixGlue::setRectToRect
extern "C" bool native_graphics_matrix_set_rect_to_rect(uintptr_t handle, const float* src,
        const float* dst, int32_t scale_to_fit) {
    const SkRect source = SkRect::MakeLTRB(src[0], src[1], src[2], src[3]);
    const SkRect destination = SkRect::MakeLTRB(dst[0], dst[1], dst[2], dst[3]);
    return reinterpret_cast<SkMatrix*>(handle)->setRectToRect(source, destination,
            static_cast<SkMatrix::ScaleToFit>(scale_to_fit));
}

// API: M:android.graphics.Matrix#setScale(float,float)
extern "C" void native_graphics_matrix_set_scale(uintptr_t handle, float sx, float sy) {
    reinterpret_cast<SkMatrix*>(handle)->setScale(sx, sy);
}

// API: M:android.graphics.Matrix#setScale(float,float,float,float)
extern "C" void native_graphics_matrix_set_scale_pivot(uintptr_t handle,
        float sx, float sy, float px, float py) {
    reinterpret_cast<SkMatrix*>(handle)->setScale(sx, sy, px, py);
}

// ABI-INTEROP: SkMatrixGlue::setRotate__FFF
extern "C" void native_graphics_matrix_set_rotate_pivot(uintptr_t handle,
        float degrees, float px, float py) {
    reinterpret_cast<SkMatrix*>(handle)->setRotate(degrees, px, py);
}

// ABI-INTEROP: SkMatrixGlue::setRotate__F
extern "C" void native_graphics_matrix_set_rotate(uintptr_t handle, float degrees) {
    reinterpret_cast<SkMatrix*>(handle)->setRotate(degrees);
}

// ABI-INTEROP: SkMatrixGlue::postTranslate
extern "C" void native_graphics_matrix_post_translate(uintptr_t handle, float dx, float dy) {
    reinterpret_cast<SkMatrix*>(handle)->postTranslate(dx, dy);
}

// API: M:android.graphics.Matrix#postScale(float,float,float,float)
extern "C" void native_graphics_matrix_post_scale_pivot(uintptr_t handle,
        float sx, float sy, float px, float py) {
    reinterpret_cast<SkMatrix*>(handle)->postScale(sx, sy, px, py);
}

// API: M:android.graphics.Matrix#getValues(float[])
extern "C" void native_graphics_matrix_get_values(uintptr_t handle, float* values) {
    const auto* matrix = reinterpret_cast<const SkMatrix*>(handle);
    for (int i = 0; i < 9; ++i) values[i] = matrix->get(i);
}

// API: M:android.graphics.Matrix#setValues(float[])
extern "C" void native_graphics_matrix_set_values(uintptr_t handle, const float* values) {
    auto* matrix = reinterpret_cast<SkMatrix*>(handle);
    for (int i = 0; i < 9; ++i) matrix->set(i, values[i]);
}

// API: M:android.graphics.Matrix#mapRect(android.graphics.RectF)
extern "C" bool native_graphics_matrix_map_rect(uintptr_t handle, float* values) {
    const auto* matrix = reinterpret_cast<const SkMatrix*>(handle);
    const SkRect source = SkRect::MakeLTRB(values[0], values[1], values[2], values[3]);
    SkRect destination;
    const bool result = matrix->mapRect(&destination, source);
    values[0] = destination.fLeft; values[1] = destination.fTop;
    values[2] = destination.fRight; values[3] = destination.fBottom;
    return result;
}

// ABI-INTEROP: SkMatrixGlue::mapPoints
extern "C" void native_graphics_matrix_map_points(uintptr_t handle, float* points, int32_t count) {
    const auto* matrix = reinterpret_cast<const SkMatrix*>(handle);
    matrix->mapPoints(reinterpret_cast<SkPoint*>(points), reinterpret_cast<const SkPoint*>(points), count);
}

// ABI-INTEROP: SkMatrixGlue::postConcat
extern "C" void native_graphics_matrix_post_concat(uintptr_t handle, uintptr_t other) {
    reinterpret_cast<SkMatrix*>(handle)->postConcat(*reinterpret_cast<const SkMatrix*>(other));
}

// ABI-INTEROP: SkMatrixGlue::invert
extern "C" bool native_graphics_matrix_invert(uintptr_t handle, uintptr_t destination) {
    return reinterpret_cast<const SkMatrix*>(handle)->invert(reinterpret_cast<SkMatrix*>(destination));
}
