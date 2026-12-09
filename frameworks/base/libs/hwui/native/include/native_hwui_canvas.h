/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <cstdint>
extern "C" {
// ABI-INTEROP: CanvasJNI::drawPaint
__attribute__((visibility("default"))) void native_graphics_canvas_draw_paint(void* value, const void* paint);
// ABI-INTEROP: CanvasJNI::drawPoint
__attribute__((visibility("default"))) void native_graphics_canvas_draw_point(void* value, float x, float y, const void* paint);
// ABI-INTEROP: CanvasJNI::drawPoints
__attribute__((visibility("default"))) void native_graphics_canvas_draw_points(void* value, const float* points, int32_t count, const void* paint);
// ABI-INTEROP: CanvasJNI::drawLine
__attribute__((visibility("default"))) void native_graphics_canvas_draw_line(void* value, const float* endpoints, const void* paint);
// ABI-INTEROP: CanvasJNI::drawLines
__attribute__((visibility("default"))) void native_graphics_canvas_draw_lines(void* value, const float* points, int32_t count, const void* paint);
// ABI-INTEROP: CanvasJNI::drawRect
__attribute__((visibility("default"))) void native_graphics_canvas_draw_rect(void* value, const float* rect, const void* paint);
// ABI-INTEROP: CanvasJNI::drawOval
__attribute__((visibility("default"))) void native_graphics_canvas_draw_oval(void* value, const float* rect, const void* paint);
// ABI-INTEROP: CanvasJNI::drawCircle
__attribute__((visibility("default"))) void native_graphics_canvas_draw_circle(void* value, float x, float y, float radius, const void* paint);
// ABI-INTEROP: CanvasJNI::drawArc
__attribute__((visibility("default"))) void native_graphics_canvas_draw_arc(void* value, const float* rect, float start, float sweep, bool center, const void* paint);
// ABI-INTEROP: CanvasJNI::drawRoundRect
__attribute__((visibility("default"))) void native_graphics_canvas_draw_round_rect(void* value, const float* rect, float x, float y, const void* paint);
// ABI-INTEROP: CanvasJNI::drawDoubleRoundRectXY
__attribute__((visibility("default"))) void native_graphics_canvas_draw_double_round_rect(void* value, const float* outer, const float* outerRadii, const float* inner, const float* innerRadii, const void* paint);
// ABI-INTEROP: CanvasJNI::drawDoubleRoundRectRadii
__attribute__((visibility("default"))) void native_graphics_canvas_draw_double_round_rect_radii(void* value, const float* outer, const float* outerRadii, const float* inner, const float* innerRadii, const void* paint);
// ABI-INTEROP: CanvasJNI::drawPath
__attribute__((visibility("default"))) void native_graphics_canvas_draw_path(void* value, const void* path, const void* paint);
// ABI-INTEROP: CanvasJNI::drawRegion
__attribute__((visibility("default"))) void native_graphics_canvas_draw_region(void* value, const void* region, const void* paint);
// ABI-INTEROP: CanvasJNI::drawColorLong
__attribute__((visibility("default"))) void native_graphics_canvas_draw_color_long(void* value, const float* color, const void* colorSpace, int32_t mode);
// ABI-INTEROP: CanvasJNI::drawBitmap
__attribute__((visibility("default"))) void native_graphics_canvas_draw_bitmap(void* value, void* peer, float x, float y, const void* paintValue, int32_t density, int32_t screenDensity, int32_t bitmapDensity);
// ABI-INTEROP: CanvasJNI::drawBitmapMatrix
__attribute__((visibility("default"))) void native_graphics_canvas_draw_bitmap_matrix(void* value, void* peer, uintptr_t matrix, const void* paint);
// ABI-INTEROP: CanvasJNI::drawBitmapRect
__attribute__((visibility("default"))) void native_graphics_canvas_draw_bitmap_rect(void* value, void* peer, const float* source, const float* destination, const void* paintValue, int32_t screenDensity, int32_t bitmapDensity);
// ABI-INTEROP: CanvasJNI::drawNinePatch
__attribute__((visibility("default"))) void native_graphics_canvas_draw_nine_patch(void* value, void* peer, const void* chunkValue, const float* bounds, const void* paintValue, int32_t density, int32_t sourceDensity);
// ABI-INTEROP: CanvasJNI::punchHole
__attribute__((visibility("default"))) void native_graphics_canvas_punch_hole(void* value, const float* bounds, float x, float y, float alpha);
// ABI-INTEROP: CanvasJNI::drawBitmapArray
__attribute__((visibility("default"))) void native_graphics_canvas_draw_bitmap_colors(void* value, const uint32_t* colors, size_t length, int32_t offset, int32_t stride, float x, float y, int32_t width, int32_t height, bool alpha, const void* paintValue);
// ABI-INTEROP: CanvasJNI::drawBitmapMesh
__attribute__((visibility("default"))) void native_graphics_canvas_draw_bitmap_mesh(void* value, void* peer, int32_t width, int32_t height, const float* vertices, const uint32_t* colors, const void* paint);
// ABI-INTEROP: CanvasJNI::drawVertices
__attribute__((visibility("default"))) void native_graphics_canvas_draw_vertices(void* value, int32_t mode, int32_t count, const float* vertices, const float* textures, const uint32_t* colors, const uint16_t* indices, int32_t indexCount, const void* paintValue);
// ABI-INTEROP: CanvasJNI::drawMesh
__attribute__((visibility("default"))) void native_graphics_canvas_draw_mesh(void* value, void* mesh, int32_t mode, const void* paint);
// ABI-INTEROP: CanvasJNI::drawGlyphs
__attribute__((visibility("default"))) void native_graphics_canvas_draw_glyphs(void* value, const int32_t* ids, const float* positions, int32_t count, const void* font, const void* paint);
// ABI-INTEROP: CanvasJNI::drawTextRunChars
__attribute__((visibility("default"))) void native_graphics_canvas_draw_text_run(void* value, const uint16_t* text, int32_t length, int32_t index, int32_t count, int32_t contextIndex, int32_t contextCount, float x, float y, int32_t bidi, const void* paintValue, void* measured);
// ABI-INTEROP: CanvasJNI::drawTextOnPathChars
__attribute__((visibility("default"))) void native_graphics_canvas_draw_text_on_path(void* value, const uint16_t* text, int32_t count, const void* path, float x, float y, int32_t bidi, const void* paintValue);
// ABI-INTEROP: CanvasJNI::clipPath
__attribute__((visibility("default"))) bool native_graphics_canvas_clip_path(void* value, const void* path, int32_t op);
// ABI-INTEROP: CanvasJNI::quickRejectPath
__attribute__((visibility("default"))) bool native_graphics_canvas_quick_reject_path(void* value, const void* path);
// ABI-INTEROP: android_view_DisplayListCanvas_getMaxTextureSize
__attribute__((visibility("default"))) int32_t native_graphics_canvas_max_texture_size();
// ABI-INTEROP: android_view_DisplayListCanvas_drawTextureLayer
__attribute__((visibility("default"))) void native_graphics_canvas_draw_texture_layer(void* value, void* layer);
// ABI-INTEROP: android_view_DisplayListCanvas_drawCircleProps
__attribute__((visibility("default"))) void native_graphics_canvas_draw_circle_properties(void* value, void* x, void* y, void* radius, void* paint);
// ABI-INTEROP: android_view_DisplayListCanvas_drawRoundRectProps
__attribute__((visibility("default"))) void native_graphics_canvas_draw_round_rect_properties(void* value, void* left, void* top, void* right, void* bottom, void* x, void* y, void* paint);
// ABI-INTEROP: android_view_DisplayListCanvas_drawRippleProps
__attribute__((visibility("default"))) void native_graphics_canvas_draw_ripple_properties(void* value, void* x, void* y, void* radius, void* paint, void* progress, void* phase, uint32_t color, void* effect);
// ABI-INTEROP: android_view_DisplayListCanvas_drawWebViewFunctor
__attribute__((visibility("default"))) void native_graphics_canvas_draw_webview_functor(void* value, int32_t functor);
// ABI-INTEROP: CanvasJNI::initRaster
__attribute__((visibility("default"))) void* native_graphics_canvas_create_bitmap(void* peer);
// ABI-INTEROP: CanvasJNI::setBitmap
__attribute__((visibility("default"))) void native_graphics_canvas_set_bitmap(void* value, void* peer);
// ABI-INTEROP: CanvasJNI::isOpaque
__attribute__((visibility("default"))) bool native_graphics_canvas_is_opaque(void* value);
// ABI-INTEROP: CanvasJNI::getWidth
__attribute__((visibility("default"))) int32_t native_graphics_canvas_width(void* value);
// ABI-INTEROP: CanvasJNI::getHeight
__attribute__((visibility("default"))) int32_t native_graphics_canvas_height(void* value);
// ABI-INTEROP: CanvasJNI::save
__attribute__((visibility("default"))) int32_t native_graphics_canvas_save(void* value, int32_t flags);
// ABI-INTEROP: CanvasJNI::restore
__attribute__((visibility("default"))) bool native_graphics_canvas_restore(void* value);
// ABI-INTEROP: CanvasJNI::getSaveCount
__attribute__((visibility("default"))) int32_t native_graphics_canvas_save_count(void* value);
// ABI-INTEROP: CanvasJNI::restoreToCount
__attribute__((visibility("default"))) void native_graphics_canvas_restore_to_count(void* value, int32_t count);
// ABI-INTEROP: CanvasJNI::saveLayer
__attribute__((visibility("default"))) int32_t native_graphics_canvas_save_layer(void* value, const float* r, const void* paint);
// ABI-INTEROP: CanvasJNI::saveLayerAlpha
__attribute__((visibility("default"))) int32_t native_graphics_canvas_save_layer_alpha(void* value, const float* r, int32_t alpha);
// ABI-INTEROP: CanvasJNI::saveUnclippedLayer
__attribute__((visibility("default"))) int32_t native_graphics_canvas_save_unclipped_layer(void* value, const int32_t* r);
// ABI-INTEROP: CanvasJNI::restoreUnclippedLayer
__attribute__((visibility("default"))) void native_graphics_canvas_restore_unclipped_layer(void* value, int32_t count, const void* paint);
// ABI-INTEROP: CanvasJNI::getMatrix
__attribute__((visibility("default"))) void native_graphics_canvas_get_matrix(void* value, uintptr_t matrix);
// ABI-INTEROP: CanvasJNI::setMatrix
__attribute__((visibility("default"))) void native_graphics_canvas_set_matrix(void* value, uintptr_t matrix);
// ABI-INTEROP: CanvasJNI::concat
__attribute__((visibility("default"))) void native_graphics_canvas_concat(void* value, uintptr_t matrix);
// ABI-INTEROP: CanvasJNI::translate
__attribute__((visibility("default"))) void native_graphics_canvas_translate(void* value, float x, float y);
// ABI-INTEROP: CanvasJNI::scale
__attribute__((visibility("default"))) void native_graphics_canvas_scale(void* value, float x, float y);
// ABI-INTEROP: CanvasJNI::rotate
__attribute__((visibility("default"))) void native_graphics_canvas_rotate(void* value, float degrees);
// ABI-INTEROP: CanvasJNI::skew
__attribute__((visibility("default"))) void native_graphics_canvas_skew(void* value, float x, float y);
// ABI-INTEROP: CanvasJNI::clipRect
__attribute__((visibility("default"))) bool native_graphics_canvas_clip_rect(void* value, const float* r, int32_t op);
// ABI-INTEROP: CanvasJNI::quickRejectRect
__attribute__((visibility("default"))) bool native_graphics_canvas_quick_reject(void* value, const float* r);
// ABI-INTEROP: CanvasJNI::getClipBounds
__attribute__((visibility("default"))) bool native_graphics_canvas_get_clip_bounds(void* value, int32_t* out);
// ABI-INTEROP: CanvasJNI::drawColor
__attribute__((visibility("default"))) void native_graphics_canvas_draw_color(void* value, uint32_t color, int32_t mode);
// ABI-INTEROP: CanvasJNI::freeCaches
__attribute__((visibility("default"))) void native_graphics_canvas_free_caches();
// ABI-INTEROP: CanvasJNI::freeTextLayoutCaches
__attribute__((visibility("default"))) void native_graphics_canvas_free_text_layout_caches();
}

