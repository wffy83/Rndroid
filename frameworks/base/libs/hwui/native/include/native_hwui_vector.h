/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif

// Original HWUI nodes: 0 Group, 1 FullPath, 2 ClipPath. Copy does not copy Group children.
__attribute__((visibility("default"))) void* native_hwui_vector_node_create(int32_t kind, const void* copy);
// Only for nodes not yet transferred to a Group or Tree.
__attribute__((visibility("default"))) void native_hwui_vector_node_destroy(void* node);
// Transfers exclusive ownership of child to group.
__attribute__((visibility("default"))) void native_hwui_vector_group_add(void* group, void* child);
// Transfers root ownership and returns one original VirtualLightRefBase strong reference.
__attribute__((visibility("default"))) void* native_hwui_vector_tree_create(void* root, const void* copy);
__attribute__((visibility("default"))) void native_hwui_vector_tree_retain(void* tree);
__attribute__((visibility("default"))) void native_hwui_vector_tree_release(void* tree);
__attribute__((visibility("default"))) void native_hwui_vector_tree_set_viewport(void* tree, float width, float height);
__attribute__((visibility("default"))) int32_t native_hwui_vector_tree_set_alpha(void* tree, float alpha);
__attribute__((visibility("default"))) float native_hwui_vector_tree_get_alpha(const void* tree);
__attribute__((visibility("default"))) void native_hwui_vector_tree_set_allow_caching(void* tree, int32_t allow);
// Original Tree::draw into this retained Canvas, using the same shallow cache state.
__attribute__((visibility("default"))) int32_t native_hwui_vector_tree_draw(void* tree, void* canvas,
        void* filter, int32_t left, int32_t top, int32_t right, int32_t bottom, bool mirror, bool reuse);
// Seven original Group transform values in rotation/pivot/scale/translation order.
__attribute__((visibility("default"))) int32_t native_hwui_vector_group_get(void* group, float* values);
__attribute__((visibility("default"))) void native_hwui_vector_group_update(void* group, const float* values);
__attribute__((visibility("default"))) void native_hwui_vector_node_set_name(void* node, const char* name);
__attribute__((visibility("default"))) int32_t native_hwui_vector_path_set_string(void* node, const char* text, size_t length, char** error);
__attribute__((visibility("default"))) void native_hwui_vector_path_set_data(void* node, const void* data);
// Original twelve 32-bit FullPath primitive property slots (floats preserve their bits).
__attribute__((visibility("default"))) int32_t native_hwui_vector_full_path_get(void* node, uint32_t* values);
__attribute__((visibility("default"))) void native_hwui_vector_full_path_update(void* node, const uint32_t* values);
__attribute__((visibility("default"))) void native_hwui_vector_full_path_clear_gradients(void* node);
__attribute__((visibility("default"))) void native_hwui_vector_full_path_set_color(void* node, int32_t stroke, uint32_t color);

#ifdef __cplusplus
}
#endif
