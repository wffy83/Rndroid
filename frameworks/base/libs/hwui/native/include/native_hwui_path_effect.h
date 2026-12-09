/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Caller supplies count >= 2 readable floats. A null result is a valid effect.
__attribute__((visibility("default"))) void* native_hwui_dash_path_effect_create(
        const float* intervals, int32_t count, float phase);
__attribute__((visibility("default"))) void native_hwui_path_effect_destroy(void* effect);
#ifdef __cplusplus
}
#endif
