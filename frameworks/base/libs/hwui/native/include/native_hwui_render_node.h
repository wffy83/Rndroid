/* SPDX-License-Identifier: Apache-2.0 */
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif
// Original RenderNode JNI property language boundary on the same HWUI object.
__attribute__((visibility("default"))) bool native_render_node_set_layer_type(void* node, int32_t type);
__attribute__((visibility("default"))) bool native_render_node_set_layer_paint(void* node, const void* paint);
__attribute__((visibility("default"))) float native_render_node_get_translation_x(void* node);
__attribute__((visibility("default"))) float native_render_node_get_translation_y(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_translation_z(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_rotation(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_rotation(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_rotation_x(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_rotation_x(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_rotation_y(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_rotation_y(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_scale_x(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_scale_x(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_scale_y(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_scale_y(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_pivot_x(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_pivot_x(void* node, float value);
__attribute__((visibility("default"))) float native_render_node_get_pivot_y(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_pivot_y(void* node, float value);
__attribute__((visibility("default"))) bool native_render_node_is_pivot_explicitly_set(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_spot_shadow_color(void* node, int32_t color);
__attribute__((visibility("default"))) bool native_render_node_set_ambient_shadow_color(void* node, int32_t color);
// Original background display-list staging operations.
__attribute__((visibility("default"))) void native_render_node_set_usage_hint(void* node, int32_t hint);
__attribute__((visibility("default"))) bool native_render_node_set_project_backwards(void* node, bool project);
__attribute__((visibility("default"))) bool native_render_node_set_projection_receiver(void* node, bool receive);
__attribute__((visibility("default"))) bool native_render_node_set_translation_x(void* node, float value);
__attribute__((visibility("default"))) bool native_render_node_set_translation_y(void* node, float value);
// Public RenderNode(String)'s newly owned native object and resident original finalizer.
// Exactly one incStrong(0) is transferred. release optionally retires the same
// uniquely owned fields/tree, then decStrong; its returned failure is owned.
typedef struct NativeRenderNodeInstance {
    void* data;
    void* (*release)(void*, bool retire_fields);
    // Consumes the same node's Weak field binding before the first publication.
    void (*bind_data)(void*, const void*, const void*);
} NativeRenderNodeInstance;
__attribute__((visibility("default"))) void native_canvas_set_compatibility_version(int32_t apiLevel);

// A present name synchronously borrows length UTF-16 units (including empty/unpaired units).
// An absent name is the original nullable String. No independent private native factory exists.
__attribute__((visibility("default"))) NativeRenderNodeInstance native_render_node_new(
        const uint16_t* name, size_t length, bool present);
__attribute__((visibility("default"))) float native_render_node_get_elevation(void* node);
__attribute__((visibility("default"))) void* native_render_node_discard_display_list(void* node);
__attribute__((visibility("default"))) void native_render_node_force_end_animators(void* node);
__attribute__((visibility("default"))) float native_render_node_get_translation_z(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_elevation(void* node, float elevation);
__attribute__((visibility("default"))) bool native_render_node_get_clip_to_outline(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_clip_to_outline(void* node, bool clip);
__attribute__((visibility("default"))) bool native_render_node_set_alpha(void* node, float alpha);
__attribute__((visibility("default"))) bool native_render_node_set_clip_to_bounds(void* node, bool clip);
__attribute__((visibility("default"))) bool native_render_node_set_bounds(void* node,
        int32_t left, int32_t top, int32_t right, int32_t bottom);
__attribute__((visibility("default"))) bool native_render_node_offset_top_bottom(void* node, int32_t offset);
__attribute__((visibility("default"))) bool native_render_node_offset_left_right(void* node, int32_t offset);
__attribute__((visibility("default"))) bool native_render_node_set_force_dark_allowed(void* node, bool allow);
__attribute__((visibility("default"))) int32_t native_render_node_get_width(void* node);
__attribute__((visibility("default"))) int32_t native_render_node_get_height(void* node);
__attribute__((visibility("default"))) bool native_render_node_has_display_list(void* node);
__attribute__((visibility("default"))) bool native_render_node_clear_stretch(void* node);
__attribute__((visibility("default"))) int32_t native_render_node_get_left(void* node);
__attribute__((visibility("default"))) int32_t native_render_node_get_top(void* node);
__attribute__((visibility("default"))) bool native_render_node_stretch(void* node, float x, float y, float width, float height);
__attribute__((visibility("default"))) bool native_render_node_set_overlapping(void* node, bool value);
__attribute__((visibility("default"))) bool native_render_node_has_identity_matrix(void* node);
__attribute__((visibility("default"))) void native_render_node_map_points(void* node, float* points, size_t count);
__attribute__((visibility("default"))) void native_render_node_map_rect(void* node, float* rectangle);
// ABI-INTEROP: android_view_RenderNode_getTransformMatrix
__attribute__((visibility("default"))) void native_render_node_get_matrix(void* node, uintptr_t matrix);
// ABI-INTEROP: android_view_RenderNode_getInverseTransformMatrix
__attribute__((visibility("default"))) void native_render_node_get_inverse_matrix(void* node, uintptr_t matrix);
typedef struct NativeRenderNodeStretchUpdate {
    float width, height, vector_x, vector_y, max_x, max_y, left, top, right, bottom;
} NativeRenderNodeStretchUpdate;
// Same original weak CompositePositionUpdateListener, not a strong enclosing View.
typedef struct NativeRenderNodePositionCallbacks {
    const void* context;
    void (*retain)(const void*);
    void (*release)(const void*);
    bool (*changed)(const void*, int64_t, int32_t, int32_t, int32_t, int32_t, void**);
    bool (*lost)(const void*, int64_t, void**);
    bool (*stretch)(const void*, int64_t, const NativeRenderNodeStretchUpdate*, void**);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeRenderNodePositionCallbacks;
__attribute__((visibility("default"))) void native_render_node_request_position_updates(
        void* node, const NativeRenderNodePositionCallbacks* callback);
__attribute__((visibility("default"))) bool native_render_node_clear_animation_matrix(void* node);
__attribute__((visibility("default"))) void* native_recording_canvas_create(void* node, int32_t width, int32_t height);
__attribute__((visibility("default"))) void native_recording_canvas_reset(void* canvas, void* node, int32_t width, int32_t height);
__attribute__((visibility("default"))) void* native_recording_canvas_release(void* canvas);
__attribute__((visibility("default"))) void* native_recording_canvas_finish(
        void* canvas, void* node, void* const* bitmapPeers, size_t count);
__attribute__((visibility("default"))) int32_t native_recording_canvas_save(void* canvas, int32_t flags);
__attribute__((visibility("default"))) bool native_recording_canvas_restore(void* canvas);
__attribute__((visibility("default"))) bool native_recording_canvas_get_clip_bounds(void* canvas, int32_t* output);
__attribute__((visibility("default"))) void native_recording_canvas_draw_text(void* canvas,
        const uint16_t* text, size_t length, float x, float y, int32_t bidiFlags, const void* paint);
__attribute__((visibility("default"))) void native_recording_canvas_restore_to_count(void* canvas, int32_t count);
__attribute__((visibility("default"))) void native_recording_canvas_translate(void* canvas, float dx, float dy);
__attribute__((visibility("default"))) void native_recording_canvas_scale(void* canvas, float sx, float sy);
__attribute__((visibility("default"))) bool native_recording_canvas_clip_rect(void* canvas, float left, float top, float right, float bottom);
__attribute__((visibility("default"))) bool native_recording_canvas_quick_reject(void* canvas, float left, float top, float right, float bottom);
__attribute__((visibility("default"))) void native_recording_canvas_draw_color(void* canvas, uint32_t color);
__attribute__((visibility("default"))) void native_recording_canvas_draw_rect(void* canvas, float left, float top, float right, float bottom, const void* paint);
__attribute__((visibility("default"))) void native_recording_canvas_draw_bitmap_rect(void* canvas, void* bitmapPeer,
        float srcLeft, float srcTop, float srcRight, float srcBottom,
        float dstLeft, float dstTop, float dstRight, float dstBottom,
        int32_t screenDensity, int32_t bitmapDensity);
__attribute__((visibility("default"))) void native_recording_canvas_enable_z(void* canvas, bool enabled);
__attribute__((visibility("default"))) void native_recording_canvas_draw_render_node(void* canvas, void* node);
__attribute__((visibility("default"))) bool native_render_node_set_outline_none(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_outline_empty(void* node);
__attribute__((visibility("default"))) bool native_render_node_set_outline_round_rect(void* node,
        int32_t left, int32_t top, int32_t right, int32_t bottom, float radius, float alpha);
#ifdef __cplusplus
}
#endif
