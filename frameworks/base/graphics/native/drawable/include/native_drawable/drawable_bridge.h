// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NativeDrawableSurface NativeDrawableSurface;
typedef struct NativeDrawableImage NativeDrawableImage;

typedef struct NativeDrawableRect {
    float left;
    float top;
    float right;
    float bottom;
} NativeDrawableRect;

typedef struct NativeDrawablePaint {
    uint32_t color;
    uint8_t alpha;
    uint8_t style;
    uint8_t stroke_cap;
    uint8_t stroke_join;
    float stroke_width;
    float stroke_miter;
    float dash_width;
    float dash_gap;
    bool anti_alias;
} NativeDrawablePaint;

typedef struct NativeDrawableImageInfo {
    int32_t width;
    int32_t height;
    int32_t frame_count;
    int32_t repetition_count;
    bool nine_patch;
} NativeDrawableImageInfo;

NativeDrawableSurface* native_drawable_surface_create(int32_t width, int32_t height,
                                                      char* error_buffer, size_t error_buffer_size);
void native_drawable_surface_destroy(NativeDrawableSurface* surface);
void native_drawable_surface_clear(NativeDrawableSurface* surface, uint32_t color);
int32_t native_drawable_surface_save(NativeDrawableSurface* surface);
int32_t native_drawable_surface_save_layer_alpha(NativeDrawableSurface* surface, uint8_t alpha);
int32_t native_drawable_surface_save_layer_tint(NativeDrawableSurface* surface, uint8_t alpha,
                                                bool has_tint, uint32_t tint, int32_t tint_mode);
void native_drawable_surface_restore_to_count(NativeDrawableSurface* surface, int32_t count);
void native_drawable_surface_translate(NativeDrawableSurface* surface, float x, float y);
void native_drawable_surface_scale(NativeDrawableSurface* surface, float x, float y, float pivot_x,
                                   float pivot_y);
void native_drawable_surface_rotate(NativeDrawableSurface* surface, float degrees, float pivot_x,
                                    float pivot_y);
bool native_drawable_surface_clip_rect(NativeDrawableSurface* surface, NativeDrawableRect rect);
bool native_drawable_surface_clip_path(NativeDrawableSurface* surface, const char* svg_path,
                                       uint8_t fill_type);
void native_drawable_surface_draw_rect(NativeDrawableSurface* surface, NativeDrawableRect rect,
                                       const NativeDrawablePaint* paint);
void native_drawable_surface_draw_oval(NativeDrawableSurface* surface, NativeDrawableRect rect,
                                       const NativeDrawablePaint* paint);
void native_drawable_surface_draw_round_rect(NativeDrawableSurface* surface,
                                             NativeDrawableRect rect, const float* radii,
                                             const NativeDrawablePaint* paint);
void native_drawable_surface_draw_ring(NativeDrawableSurface* surface, NativeDrawableRect rect,
                                       float inner_radius, float thickness,
                                       const NativeDrawablePaint* paint);
void native_drawable_surface_apply_src_in_color(NativeDrawableSurface* surface, uint32_t color);
bool native_drawable_surface_draw_path(NativeDrawableSurface* surface, const char* svg_path,
                                       float trim_start, float trim_end, float trim_offset,
                                       uint8_t fill_type, const NativeDrawablePaint* paint,
                                       char* error_buffer, size_t error_buffer_size);
bool native_drawable_surface_draw_morphed_path(NativeDrawableSurface* surface,
                                               const char* from_svg_path, const char* to_svg_path,
                                               float fraction, float trim_start, float trim_end,
                                               float trim_offset, uint8_t fill_type,
                                               const NativeDrawablePaint* paint, char* error_buffer,
                                               size_t error_buffer_size);
bool native_drawable_surface_draw_linear_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float start_x, float start_y,
        float end_x, float end_y, const uint32_t* colors, const float* positions,
        size_t color_count, uint8_t shape, const float* radii, float inner_radius, float thickness,
        const NativeDrawablePaint* paint, char* error_buffer, size_t error_buffer_size);
bool native_drawable_surface_draw_radial_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float center_x, float center_y,
        float radius, const uint32_t* colors, const float* positions, size_t color_count,
        uint8_t shape, const float* radii, float inner_radius, float thickness,
        const NativeDrawablePaint* paint, char* error_buffer, size_t error_buffer_size);

NativeDrawableImage* native_drawable_image_decode(const uint8_t* bytes, size_t size,
                                                  NativeDrawableImageInfo* info, char* error_buffer,
                                                  size_t error_buffer_size);
bool native_drawable_surface_draw_sweep_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float center_x, float center_y,
        const uint32_t* colors, const float* positions, size_t color_count, uint8_t shape,
        const float* radii, float inner_radius, float thickness, const NativeDrawablePaint* paint,
        char* error_buffer, size_t error_buffer_size);
void native_drawable_image_destroy(NativeDrawableImage* image);
bool native_drawable_image_set_repetition_count(NativeDrawableImage* image, int32_t count);
int32_t native_drawable_image_advance(NativeDrawableImage* image);
int32_t native_drawable_image_frame_duration(const NativeDrawableImage* image, int32_t frame);
bool native_drawable_surface_draw_image(NativeDrawableSurface* surface,
                                        const NativeDrawableImage* image,
                                        NativeDrawableRect destination, uint8_t alpha, bool filter,
                                        bool mirror_x, int32_t tile_x, int32_t tile_y,
                                        float tile_width, float tile_height, char* error_buffer,
                                        size_t error_buffer_size);
bool native_drawable_surface_draw_nine_patch(NativeDrawableSurface* surface,
                                             const NativeDrawableImage* image,
                                             NativeDrawableRect destination, uint8_t alpha,
                                             bool filter, char* error_buffer,
                                             size_t error_buffer_size);

bool native_drawable_surface_copy_argb8888(const NativeDrawableSurface* surface, uint8_t* output,
                                           size_t output_size, char* error_buffer,
                                           size_t error_buffer_size);
bool native_drawable_surface_encode_png(const NativeDrawableSurface* surface,
                                        const uint8_t** output, size_t* output_size,
                                        char* error_buffer, size_t error_buffer_size);
void native_drawable_encoded_bytes_destroy(const uint8_t* bytes, size_t size);

#ifdef __cplusplus
}
#endif
