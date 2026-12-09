/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_path_effect.h"
#include "SkDashPathEffect.h"
#include "SkPathEffect.h"

void* native_hwui_dash_path_effect_create(const float* intervals, int32_t count, float phase) {
    // PathEffect.cpp's original Dash_constructor ignores an unmatched last entry.
    return SkDashPathEffect::Make(intervals, count & ~1, phase).release();
}

void native_hwui_path_effect_destroy(void* effect) {
    SkSafeUnref(static_cast<SkPathEffect*>(effect));
}
