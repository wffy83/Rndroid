/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "native_hwui_render_node.h"

// Same RootRenderNode ErrorHandler object. The two terminal operations remain
// on the actual calling RenderThread, not a UI Handler or per-Root error slot.
typedef struct NativeHwuiErrorHandlerReference {
    void* (*on_error)(const uint16_t*, size_t);
    void (*discard_error)(void*);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeHwuiErrorHandlerReference;

// ABI-INTEROP: original nSetFrameCallback / GlobalRef / CallObjectMethod.
// The drawing record is borrowed by the setter, retained by the same native
// slot. outward publishes an owned same-callback snapshot only after its roots
// complete; failure is an owned Runtime error and leaves the output null.
typedef struct NativeHwuiFrameCommitReference {
    const void* context; // owned, nullable result from drawing.invoke
    void (*release)(const void*);
    void* (*invoke)(const void*, bool);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeHwuiFrameCommitReference;
typedef struct NativeHwuiFrameDrawingReference {
    const void* context;
    void (*retain)(const void*);
    void (*release)(const void*);
    void* (*outward)(const void*, const void**);
    void* (*invoke)(const void*, int32_t, int64_t, NativeHwuiFrameCommitReference*);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeHwuiFrameDrawingReference;

// ABI-INTEROP: original nSetASurfaceTransactionCallback / nSetPrepareSurfaceControlForWebviewCallback.
// Each transfers one callback strong to the original queued/context std::function.
typedef struct NativeHwuiOverlayPrepareReference {
    void* context;
    void (*release)(void*);
    void* (*invoke)(void*);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeHwuiOverlayPrepareReference;
typedef struct NativeHwuiOverlayMergeReference {
    void* context;
    void (*release)(void*);
    void* (*invoke)(void*, void* transaction, void* surface, int64_t frame, bool* output);
    void (*release_error)(void*);
    void (*report_error)(void*);
} NativeHwuiOverlayMergeReference;

#ifdef __cplusplus
extern "C" {
__attribute__((visibility("default"))) void* native_hwui_hardware_renderer_create_texture_layer(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_push_layer_update(void* proxy, void* layer);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_cancel_layer_update(void* proxy, void* layer);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_detach_surface_texture(void* proxy, void* layer);
__attribute__((visibility("default"))) bool native_hwui_hardware_renderer_copy_layer_into(void* proxy, void* layer, void* peer);
#endif
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_register_animating_node(void* root, void* node);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_register_vector_drawable_animator(void* root, void* animator);
__attribute__((visibility("default"))) NativeRenderNodeInstance native_hwui_hardware_renderer_create_root_render_node(const NativeHwuiErrorHandlerReference* callback);
__attribute__((visibility("default"))) void native_hwui_set_rt_animations_enabled(bool enabled);
// ABI-INTEROP: original HardwareRenderer nSetContextPriority.
__attribute__((visibility("default"))) void native_hwui_set_context_priority(int priority);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_preload(void);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_trim_memory(int level);
// ABI-INTEROP: android_view_ThreadedRenderer_setupShadersDiskCache.
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_setup_shader_disk_cache(const char* egl_path, const char* skia_path);
__attribute__((visibility("default"))) void native_hwui_send_device_density_for_debugging(int density_dpi);
__attribute__((visibility("default"))) void native_hwui_free_text_layout_caches(void);
__attribute__((visibility("default"))) void native_bitmap_set_default_density(int density_dpi);
__attribute__((visibility("default"))) void* native_hwui_hardware_renderer_create_proxy(bool translucent, void* root);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_debugging_enabled(bool enabled);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_is_system_or_persistent(bool enabled);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_name(void* proxy, const uint16_t* name, size_t length, bool present);
__attribute__((visibility("default"))) int32_t native_hwui_hardware_renderer_get_render_thread_tid(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_rotate_process_stats_buffer(void);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_process_stats_buffer(int32_t fd);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_is_high_end_gfx(bool enabled);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_is_low_ram(bool enabled);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_isolated(bool enabled);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_init_display_info(int32_t width, int32_t height, float refresh_rate, int32_t wide_color_dataspace, int64_t app_vsync_offset, int64_t presentation_deadline, bool support_fp16, bool support_mixed_color_spaces);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_notify_frame_pending(void* proxy);
// ABI-INTEROP: android_view_ThreadedRenderer_notifyExpensiveFrame
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_notify_expensive_frame(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_notify_callback_pending(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_surface(void* proxy, void* window, bool discard_buffer);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_allocate_buffers(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_stopped(void* proxy, bool stopped);
// ABI-INTEROP: original nPause / nIsDrawingEnabled.
__attribute__((visibility("default"))) bool native_hwui_hardware_renderer_pause(void* proxy);
__attribute__((visibility("default"))) bool native_hwui_hardware_renderer_is_drawing_enabled(void);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_fence(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_target_hdr_sdr_ratio(void* proxy, float ratio);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_force_draw_next_frame(void* proxy);
__attribute__((visibility("default"))) int32_t native_hwui_hardware_renderer_sync_and_draw_frame(void* proxy, const int64_t* frame, size_t length);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_frame_callback(void* proxy, const NativeHwuiFrameDrawingReference* callback);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_a_surface_transaction_callback(void* proxy, const NativeHwuiOverlayMergeReference* callback);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_prepare_surface_control_for_webview_callback(void* proxy, const NativeHwuiOverlayPrepareReference* callback);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_surface_control(void* proxy, void* surface_control);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_add_observer(void* proxy, void* observer);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_remove_observer(void* proxy, void* observer);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_high_contrast_text(bool enabled);
// ABI-INTEROP: original Cleaner nDeleteProxy. root is synchronously borrowed;
// callback/RT final retirement takes a same native strong until proxy/context
// have been destroyed on the original RT queue, without waiting on its caller.
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_delete_proxy(void* proxy, void* root);
__attribute__((visibility("default"))) bool native_hwui_hardware_renderer_load_system_properties(void* proxy);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_opaque(void* proxy, bool opaque);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_light_alpha(void* proxy, float ambient, float spot);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_light_geometry(void* proxy, float x, float y, float z, float radius);
__attribute__((visibility("default"))) float native_hwui_hardware_renderer_set_color_mode(void* proxy, int32_t mode);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_set_force_dark(void* proxy, bool enabled);
__attribute__((visibility("default"))) bool native_hwui_hardware_renderer_is_webview_overlays_enabled(void);
__attribute__((visibility("default"))) void* native_hwui_hardware_renderer_destroy(void* proxy, void* root);
__attribute__((visibility("default"))) void native_hwui_hardware_renderer_destroy_hardware_resources(void* proxy);
#ifdef __cplusplus
}
#endif
