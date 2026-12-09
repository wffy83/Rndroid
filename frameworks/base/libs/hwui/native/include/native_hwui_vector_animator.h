/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
typedef struct NativeHwuiVectorFinishedReference {
    const void* context;
    void (*release)(const void*);
    void (*invoke)(const void*, int32_t);
} NativeHwuiVectorFinishedReference;
#ifdef __cplusplus
extern "C" {
#endif
// Original PropertyValuesAnimatorSet with one VirtualLightRefBase reference.
__attribute__((visibility("default"))) void* native_hwui_vector_animator_create(void);
__attribute__((visibility("default"))) void native_hwui_vector_animator_release(void* animator);
__attribute__((visibility("default"))) void native_hwui_vector_animator_set_target(void* animator, void* tree);
__attribute__((visibility("default"))) void* native_hwui_vector_animator_group_holder(void* node, int property, float start, float end);
__attribute__((visibility("default"))) void* native_hwui_vector_animator_path_holder(void* node, int property, float start, float end);
__attribute__((visibility("default"))) void* native_hwui_vector_animator_path_data_holder(void* node, const void* start, const void* end);
__attribute__((visibility("default"))) void* native_hwui_vector_animator_color_holder(void* node, int property, int start, int end);
__attribute__((visibility("default"))) void* native_hwui_vector_animator_alpha_holder(void* tree, float start, float end);
__attribute__((visibility("default"))) void native_hwui_vector_animator_float_data(void* holder, const float* data, int length);
__attribute__((visibility("default"))) void native_hwui_vector_animator_int_data(void* holder, const int* data, int length);
__attribute__((visibility("default"))) void native_hwui_vector_animator_add(void* set, void* holder, void* interpolator, int64_t delay, int64_t duration, int repeat_count, int repeat_mode);
__attribute__((visibility("default"))) void native_hwui_vector_animator_start(void* set, const NativeHwuiVectorFinishedReference* callback, int32_t id);
__attribute__((visibility("default"))) void native_hwui_vector_animator_end(void* set);
__attribute__((visibility("default"))) void native_hwui_vector_animator_release_unadded_holder(void* holder);
#ifdef __cplusplus
}
#endif
