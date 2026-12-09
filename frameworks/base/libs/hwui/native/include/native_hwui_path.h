/* SPDX-License-Identifier: Apache-2.0 */
#pragma once

#include <stddef.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Exclusive SkPath handles. No JNI or language-runtime allocation registry.
// ABI-INTEROP: SkPathGlue::init_Path
__attribute__((visibility("default"))) void* native_hwui_path_copy(const void* source);
// ABI-INTEROP: SkPathGlue::transform__MatrixPath
__attribute__((visibility("default"))) void native_hwui_path_transform(const void*,uintptr_t,void*);
// ABI-INTEROP: SkPathGlue::addCircle
__attribute__((visibility("default"))) void native_hwui_path_add_circle(void*,float,float,float,int);
// ABI-INTEROP: SkPathGlue::addOval
__attribute__((visibility("default"))) void native_hwui_path_add_oval(void*,const float*,int);
// ABI-INTEROP: SkPathGlue::addRoundRectXY
__attribute__((visibility("default"))) void native_hwui_path_add_round_rect(void*,const float*,float,float,int);
// ABI-INTEROP: SkPathGlue::addRoundRect8
__attribute__((visibility("default"))) void native_hwui_path_add_round_rect_radii(void*,const float*,const float*,int);
// ABI-INTEROP: SkPathGlue::rMoveTo
__attribute__((visibility("default"))) void native_hwui_path_r_move_to(void*,float,float);
// ABI-INTEROP: SkPathGlue::rLineTo
__attribute__((visibility("default"))) void native_hwui_path_r_line_to(void*,float,float);
// ABI-INTEROP: SkPathGlue::quadTo__FFFF
__attribute__((visibility("default"))) void native_hwui_path_quad_to(void*,float,float,float,float);
// ABI-INTEROP: SkPathGlue::rQuadTo
__attribute__((visibility("default"))) void native_hwui_path_r_quad_to(void*,float,float,float,float);
// ABI-INTEROP: SkPathGlue::rCubicTo
__attribute__((visibility("default"))) void native_hwui_path_r_cubic_to(void*,float,float,float,float,float,float);
// ABI-INTEROP: SkPathGlue::close
__attribute__((visibility("default"))) void native_hwui_path_close(void* path);
// ABI-INTEROP: SkPathGlue::op
__attribute__((visibility("default"))) bool native_hwui_path_op(void* path,const void* other,int operation);
// ABI-INTEROP: SkPathGlue::reset
__attribute__((visibility("default")))
void native_hwui_path_reset(void* path);
// ABI-INTEROP: SkPathGlue::getFillType
__attribute__((visibility("default")))
int native_hwui_path_get_fill_type(const void* path);
// ABI-INTEROP: SkPathGlue::setFillType
__attribute__((visibility("default")))
void native_hwui_path_set_fill_type(void* path, int fill);
// ABI-INTEROP: SkPathGlue::lineTo__FF
__attribute__((visibility("default")))
void native_hwui_path_line_to(void* path, float x, float y);
// ABI-INTEROP: SkPathGlue::addRect
__attribute__((visibility("default")))
void native_hwui_path_add_rect(void* path, const float* bounds, int direction);
__attribute__((visibility("default"))) void native_hwui_path_compute_bounds(const void* path, float* output);
__attribute__((visibility("default"))) void* native_hwui_path_create(void);
__attribute__((visibility("default"))) bool native_hwui_path_is_empty(const void* path);
__attribute__((visibility("default"))) void native_hwui_path_destroy(void* path);
__attribute__((visibility("default"))) void native_hwui_path_move_to(void* path, float x, float y);
__attribute__((visibility("default"))) void native_hwui_path_cubic_to(void* path,
        float x1, float y1, float x2, float y2, float x3, float y3);
// Emits the original Path.approximate triples synchronously; values are borrowed
// only for this callback and are released by the libhwui allocating owner.
__attribute__((visibility("default"))) void native_hwui_path_approximate(
        const void* path, float acceptable_error, void* context,
        void (*emit)(void* context, const float* values, size_t length));

#ifdef __cplusplus
}
#endif
