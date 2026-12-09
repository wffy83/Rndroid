/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_color_filter.h"
#include "SkColorFilter.h"
#include "SkBlendMode.h"

// Same original SkColorFilterGlue::CreateBlendModeFilter, not a second engine.
void* native_hwui_color_filter_create_blend(uint32_t color, int32_t mode) {
    return SkColorFilters::Blend(color, static_cast<SkBlendMode>(mode)).release();
}
void native_hwui_color_filter_release(void* filter) {
    SkSafeUnref(static_cast<SkColorFilter*>(filter));
}
