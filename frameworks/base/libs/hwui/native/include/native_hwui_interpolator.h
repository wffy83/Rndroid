/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
__attribute__((visibility("default"))) void* native_hwui_interpolator_accelerate_decelerate(void);
__attribute__((visibility("default"))) void* native_hwui_interpolator_decelerate(float factor);
__attribute__((visibility("default"))) void* native_hwui_interpolator_accelerate(float factor);
__attribute__((visibility("default"))) void* native_hwui_interpolator_anticipate(float tension);
__attribute__((visibility("default"))) void* native_hwui_interpolator_overshoot(float tension);
__attribute__((visibility("default"))) void* native_hwui_interpolator_anticipate_overshoot(float tension);
__attribute__((visibility("default"))) void* native_hwui_interpolator_cycle(float cycles);
__attribute__((visibility("default"))) void* native_hwui_interpolator_bounce(void);
__attribute__((visibility("default"))) void* native_hwui_interpolator_linear(void);
__attribute__((visibility("default"))) void* native_hwui_interpolator_path(const float* x, const float* y, size_t count);
// ABI-INTEROP: android.graphics.Interpolator native peer, replacing its JNI calls.
__attribute__((visibility("default"))) void* native_hwui_graphics_interpolator_new(int values, int frames);
__attribute__((visibility("default"))) void native_hwui_graphics_interpolator_delete(void* interpolator);
__attribute__((visibility("default"))) bool native_hwui_graphics_interpolator_set_key_frame(
        void* interpolator, int index, int32_t time, const float* values);
__attribute__((visibility("default"))) int native_hwui_graphics_interpolator_time_to_values(
        const void* interpolator, int32_t time, float* values);
#ifdef __cplusplus
}
#endif
