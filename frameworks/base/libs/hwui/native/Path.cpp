/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_path.h"

#include <SkPath.h>
#include <SkPathOps.h>

// ABI-INTEROP: SkPathGlue::isConvex
extern "C" __attribute__((visibility("default"))) bool native_hwui_path_is_convex(const void* path) {
    return static_cast<const SkPath*>(path)->isConvex();
}
// ABI-INTEROP: SkPathGlue::set
extern "C" __attribute__((visibility("default"))) void native_hwui_path_set(void* path, const void* source) {
    *static_cast<SkPath*>(path) = *static_cast<const SkPath*>(source);
}
// ABI-INTEROP: SkPathGlue::rewind
extern "C" __attribute__((visibility("default"))) void native_hwui_path_rewind(void* path) {
    static_cast<SkPath*>(path)->rewind();
}

// ABI-INTEROP: SkPathGlue::rMoveTo
extern "C" void native_hwui_path_r_move_to(void* path,float x,float y){static_cast<SkPath*>(path)->rMoveTo(x,y);}
// ABI-INTEROP: SkPathGlue::rLineTo
extern "C" void native_hwui_path_r_line_to(void* path,float x,float y){static_cast<SkPath*>(path)->rLineTo(x,y);}
// ABI-INTEROP: SkPathGlue::quadTo__FFFF
extern "C" void native_hwui_path_quad_to(void* path,float x1,float y1,float x2,float y2){static_cast<SkPath*>(path)->quadTo(x1,y1,x2,y2);}
// ABI-INTEROP: SkPathGlue::rQuadTo
extern "C" void native_hwui_path_r_quad_to(void* path,float x1,float y1,float x2,float y2){static_cast<SkPath*>(path)->rQuadTo(x1,y1,x2,y2);}
// ABI-INTEROP: SkPathGlue::rCubicTo
extern "C" void native_hwui_path_r_cubic_to(void* path,float x1,float y1,float x2,float y2,float x3,float y3){static_cast<SkPath*>(path)->rCubicTo(x1,y1,x2,y2,x3,y3);}

// ABI-INTEROP: SkPathGlue::close
extern "C" void native_hwui_path_close(void* path) { static_cast<SkPath*>(path)->close(); }
// ABI-INTEROP: SkPathGlue::op
extern "C" bool native_hwui_path_op(void* path, const void* other, int operation) {
    return Op(*static_cast<SkPath*>(path), *static_cast<const SkPath*>(other),
            static_cast<SkPathOp>(operation), static_cast<SkPath*>(path));
}

// ABI-INTEROP: SkPathGlue::reset
extern "C" void native_hwui_path_reset(void* path) {
    static_cast<SkPath*>(path)->reset();
}
// ABI-INTEROP: SkPathGlue::getFillType
extern "C" int native_hwui_path_get_fill_type(const void* path) {
    return static_cast<int>(static_cast<const SkPath*>(path)->getFillType());
}
// ABI-INTEROP: SkPathGlue::setFillType
extern "C" void native_hwui_path_set_fill_type(void* path, int fill) {
    static_cast<SkPath*>(path)->setFillType(static_cast<SkPathFillType>(fill));
}
// ABI-INTEROP: SkPathGlue::lineTo__FF
extern "C" void native_hwui_path_line_to(void* path, float x, float y) {
    static_cast<SkPath*>(path)->lineTo(x, y);
}
// ABI-INTEROP: SkPathGlue::addRect
extern "C" void native_hwui_path_add_rect(void* path, const float* bounds, int direction) {
    static_cast<SkPath*>(path)->addRect(bounds[0], bounds[1], bounds[2], bounds[3],
            static_cast<SkPathDirection>(direction));
}

// ABI-INTEROP: SkPathGlue::computeBounds
extern "C" void native_hwui_path_compute_bounds(const void* path, float* output) {
    const SkRect& bounds = static_cast<const SkPath*>(path)->getBounds();
    output[0] = bounds.left();
    output[1] = bounds.top();
    output[2] = bounds.right();
    output[3] = bounds.bottom();
}

void* native_hwui_path_create() {
    return new SkPath();
}

// API: M:android.graphics.Path#isEmpty()
extern "C" bool native_hwui_path_is_empty(const void* path) {
    return static_cast<const SkPath*>(path)->isEmpty();
}

void native_hwui_path_destroy(void* path) {
    delete static_cast<SkPath*>(path);
}

void native_hwui_path_move_to(void* path, float x, float y) {
    static_cast<SkPath*>(path)->moveTo(x, y);
}

void native_hwui_path_cubic_to(void* path,
        float x1, float y1, float x2, float y2, float x3, float y3) {
    static_cast<SkPath*>(path)->cubicTo(x1, y1, x2, y2, x3, y3);
}
