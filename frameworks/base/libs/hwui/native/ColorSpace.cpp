// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <SkColorSpace.h>

// The original android_graphics_ColorSpace nativeCreate operation, without JNI.
extern "C" __attribute__((visibility("default"))) void* native_color_space_rgb_create(
        const float* parameters, const float* transform) {
    skcms_TransferFunction p;
    p.a = parameters[0];
    p.b = parameters[1];
    p.c = parameters[2];
    p.d = parameters[3];
    p.e = parameters[4];
    p.f = parameters[5];
    p.g = parameters[6];
    skcms_Matrix3x3 xyz;
    for (int column = 0; column < 3; ++column) {
        for (int row = 0; row < 3; ++row) {
            xyz.vals[row][column] = transform[column * 3 + row];
        }
    }
    return SkColorSpace::MakeRGB(p, xyz).release();
}

extern "C" __attribute__((visibility("default"))) void native_color_space_rgb_destroy(void* value) {
    SkSafeUnref(static_cast<SkColorSpace*>(value));
}
