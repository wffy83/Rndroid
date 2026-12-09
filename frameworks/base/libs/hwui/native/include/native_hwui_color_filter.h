/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Original ColorFilter.cpp create/finalizer language boundary; one owned Skia ref.
__attribute__((visibility("default"))) void* native_hwui_color_filter_create_blend(
        uint32_t color, int32_t mode);
__attribute__((visibility("default"))) void native_hwui_color_filter_release(void* filter);
#ifdef __cplusplus
}
#endif
