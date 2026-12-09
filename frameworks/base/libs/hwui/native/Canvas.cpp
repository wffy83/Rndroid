/* SPDX-License-Identifier: Apache-2.0 */
// Original CanvasJNI language boundary over the same shared android::Canvas.
// No renderer, Skia cache, bitmap storage or graphics state is duplicated.
#include "include/native_hwui_canvas.h"
#include "hwui/Canvas.h"
#include "hwui/Bitmap.h"
#include "hwui/Paint.h"
#include "../jni/NativeBitmap.h"
#include "../jni/FontUtils.h"
#include "Mesh.h"
#include <SkBitmap.h>
#include <SkBlendMode.h>
#include <SkClipOp.h>
#include <SkMatrix.h>
#include <SkRect.h>
#include <SkRegion.h>
#include <SkRRect.h>
#include <SkPath.h>
#include <SkColorSpace.h>
#include <SkVertices.h>
#include <SkBlender.h>
#include <SkPixmap.h>
#include "DeferredLayerUpdater.h"
#include "CanvasProperty.h"
#ifdef __ANDROID__
#include "renderthread/RenderProxy.h"
#endif
#include <SkRuntimeEffect.h>
#include "pipeline/skia/AnimatedDrawables.h"
#include <SkGraphics.h>
#include <log/log.h>
#include <minikin/Layout.h>
using android::Canvas;
// ABI-INTEROP: CanvasJNI::get_canvas
static Canvas* canvas(void* value) { return static_cast<Canvas*>(value); }

// ABI-INTEROP: CanvasJNI::drawPaint
extern "C" void native_graphics_canvas_draw_paint(void* value, const void* paint) {
    canvas(value)->drawPaint(*static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawPoint
extern "C" void native_graphics_canvas_draw_point(void* value, float x, float y, const void* paint) {
    canvas(value)->drawPoint(x, y, *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawPoints
extern "C" void native_graphics_canvas_draw_points(void* value, const float* points, int32_t count,
        const void* paint) {
    canvas(value)->drawPoints(points, count, *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawLine
extern "C" void native_graphics_canvas_draw_line(void* value, const float* endpoints, const void* paint) {
    canvas(value)->drawLine(endpoints[0], endpoints[1], endpoints[2], endpoints[3],
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawLines
extern "C" void native_graphics_canvas_draw_lines(void* value, const float* points, int32_t count,
        const void* paint) {
    canvas(value)->drawLines(points, count, *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawRect
extern "C" void native_graphics_canvas_draw_rect(void* value, const float* rect, const void* paint) {
    canvas(value)->drawRect(rect[0], rect[1], rect[2], rect[3],
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawOval
extern "C" void native_graphics_canvas_draw_oval(void* value, const float* rect, const void* paint) {
    canvas(value)->drawOval(rect[0], rect[1], rect[2], rect[3],
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawCircle
extern "C" void native_graphics_canvas_draw_circle(void* value, float x, float y, float radius,
        const void* paint) {
    canvas(value)->drawCircle(x, y, radius, *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawArc
extern "C" void native_graphics_canvas_draw_arc(void* value, const float* rect, float start,
        float sweep, bool center, const void* paint) {
    canvas(value)->drawArc(rect[0], rect[1], rect[2], rect[3], start, sweep, center,
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawRoundRect
extern "C" void native_graphics_canvas_draw_round_rect(void* value, const float* rect, float x,
        float y, const void* paint) {
    canvas(value)->drawRoundRect(rect[0], rect[1], rect[2], rect[3], x, y,
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawDoubleRoundRectXY
extern "C" void native_graphics_canvas_draw_double_round_rect(void* value, const float* outer,
        const float* outerRadii, const float* inner, const float* innerRadii, const void* paint) {
    canvas(value)->drawDoubleRoundRectXY(outer[0],outer[1],outer[2],outer[3],outerRadii[0],outerRadii[1],
        inner[0],inner[1],inner[2],inner[3],innerRadii[0],innerRadii[1],
        *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawDoubleRoundRectRadii
extern "C" void native_graphics_canvas_draw_double_round_rect_radii(void* value, const float* outer,
        const float* outerRadii, const float* inner, const float* innerRadii, const void* paint) {
    canvas(value)->drawDoubleRoundRectRadii(outer[0],outer[1],outer[2],outer[3],outerRadii,
        inner[0],inner[1],inner[2],inner[3],innerRadii,*static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawPath
extern "C" void native_graphics_canvas_draw_path(void* value, const void* path, const void* paint) {
    canvas(value)->drawPath(*static_cast<const SkPath*>(path), *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawRegion
extern "C" void native_graphics_canvas_draw_region(void* value, const void* region, const void* paint) {
    canvas(value)->drawRegion(*static_cast<const SkRegion*>(region), *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawColorLong
extern "C" void native_graphics_canvas_draw_color_long(void* value, const float* color,
        const void* colorSpace, int32_t mode) {
    android::Paint paint;
    paint.setColor4f({color[0],color[1],color[2],color[3]}, const_cast<SkColorSpace*>(
        static_cast<const SkColorSpace*>(colorSpace)));
    paint.setBlendMode(static_cast<SkBlendMode>(mode));
    canvas(value)->drawPaint(paint);
}
// ABI-INTEROP: CanvasJNI::drawBitmap
extern "C" void native_graphics_canvas_draw_bitmap(void* value, void* peer, float x, float y,
        const void* paintValue, int32_t density, int32_t screenDensity, int32_t bitmapDensity) {
    auto& bitmap = *native_bitmap_peer_bitmap(peer);
    auto* paint = static_cast<const android::Paint*>(paintValue);
    if (density == bitmapDensity || density == 0 || bitmapDensity == 0) {
        if (screenDensity != 0 && screenDensity != bitmapDensity) {
            android::Paint filtered;
            if (paint) filtered = *paint;
            filtered.setFilterBitmap(true);
            canvas(value)->drawBitmap(bitmap,x,y,&filtered);
        } else canvas(value)->drawBitmap(bitmap,x,y,paint);
    } else {
        canvas(value)->save(android::SaveFlags::MatrixClip);
        const float scale = density / static_cast<float>(bitmapDensity);
        canvas(value)->translate(x,y);
        canvas(value)->scale(scale,scale);
        android::Paint filtered;
        if (paint) filtered = *paint;
        filtered.setFilterBitmap(true);
        canvas(value)->drawBitmap(bitmap,0,0,&filtered);
        canvas(value)->restore();
    }
}
// ABI-INTEROP: CanvasJNI::drawBitmapMatrix
extern "C" void native_graphics_canvas_draw_bitmap_matrix(void* value, void* peer, uintptr_t matrix,
        const void* paint) {
    canvas(value)->drawBitmap(*native_bitmap_peer_bitmap(peer),*reinterpret_cast<const SkMatrix*>(matrix),
        static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawBitmapRect
extern "C" void native_graphics_canvas_draw_bitmap_rect(void* value, void* peer, const float* source,
        const float* destination, const void* paintValue, int32_t screenDensity, int32_t bitmapDensity) {
    auto& bitmap = *native_bitmap_peer_bitmap(peer);
    auto* paint = static_cast<const android::Paint*>(paintValue);
    android::Paint filtered;
    if (screenDensity != 0 && screenDensity != bitmapDensity) {
        if (paint) filtered = *paint;
        filtered.setFilterBitmap(true);
        paint = &filtered;
    }
    canvas(value)->drawBitmap(bitmap,source[0],source[1],source[2],source[3],
        destination[0],destination[1],destination[2],destination[3],paint);
}
// ABI-INTEROP: CanvasJNI::drawNinePatch
extern "C" void native_graphics_canvas_draw_nine_patch(void* value, void* peer, const void* chunkValue,
        const float* bounds, const void* paintValue, int32_t density, int32_t sourceDensity) {
    auto& bitmap = *native_bitmap_peer_bitmap(peer);
    const auto* chunk = static_cast<const android::Res_png_9patch*>(chunkValue);
    const auto* paint = static_cast<const android::Paint*>(paintValue);
    if (density == sourceDensity || density == 0 || sourceDensity == 0) {
        canvas(value)->drawNinePatch(bitmap,*chunk,bounds[0],bounds[1],bounds[2],bounds[3],paint);
    } else {
        canvas(value)->save(android::SaveFlags::MatrixClip);
        const float scale = density / static_cast<float>(sourceDensity);
        canvas(value)->translate(bounds[0],bounds[1]);
        canvas(value)->scale(scale,scale);
        android::Paint filtered;
        if (paint) filtered = *paint;
        filtered.setFilterBitmap(true);
        canvas(value)->drawNinePatch(bitmap,*chunk,0,0,(bounds[2]-bounds[0])/scale,
            (bounds[3]-bounds[1])/scale,&filtered);
        canvas(value)->restore();
    }
}
// ABI-INTEROP: CanvasJNI::punchHole
extern "C" void native_graphics_canvas_punch_hole(void* value, const float* bounds, float x,
        float y, float alpha) {
    canvas(value)->punchHole(SkRRect::MakeRectXY(
        SkRect::MakeLTRB(bounds[0],bounds[1],bounds[2],bounds[3]),x,y),alpha);
}

// ABI-INTEROP: CanvasJNI::drawBitmapArray
extern "C" void native_graphics_canvas_draw_bitmap_colors(void* value, const uint32_t* colors,
        size_t length, int32_t offset, int32_t stride, float x, float y, int32_t width,
        int32_t height, bool alpha, const void* paintValue) {
    SkBitmap bitmap;
    bitmap.setInfo(SkImageInfo::Make(width, height, alpha ? kN32_SkColorType : kRGB_565_SkColorType,
        kPremul_SkAlphaType));
    sk_sp<android::Bitmap> owner = android::Bitmap::allocateHeapBitmap(&bitmap);
    if (!owner) return; // original native helper has this legitimate null allocation outcome
    // The original signed-stride color carrier is borrowed row by row. Its
    // actual validated bounds stay explicit instead of converting a negative
    // Java stride into an unbounded unsigned native rowBytes value.
    auto sourceInfo = SkImageInfo::Make(width,1,kBGRA_8888_SkColorType,kUnpremul_SkAlphaType,SkColorSpace::MakeSRGB());
    for (int32_t row=0; row<height; ++row) {
        const int64_t start = int64_t(offset) + int64_t(row)*stride;
        LOG_ALWAYS_FATAL_IF(start<0 || start+width>int64_t(length), "bad length");
        SkPixmap source(sourceInfo,colors+start,size_t(width)*sizeof(uint32_t));
        bitmap.writePixels(source,0,row);
    }
    canvas(value)->drawBitmap(*owner,x,y,static_cast<const android::Paint*>(paintValue));
}
// ABI-INTEROP: CanvasJNI::drawBitmapMesh
extern "C" void native_graphics_canvas_draw_bitmap_mesh(void* value, void* peer, int32_t width,
        int32_t height, const float* vertices, const uint32_t* colors, const void* paint) {
    canvas(value)->drawBitmapMesh(*native_bitmap_peer_bitmap(peer),width,height,vertices,
        reinterpret_cast<const int*>(colors),static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawVertices
extern "C" void native_graphics_canvas_draw_vertices(void* value, int32_t mode, int32_t count,
        const float* vertices, const float* textures, const uint32_t* colors,
        const uint16_t* indices, int32_t indexCount, const void* paintValue) {
    auto* paint = static_cast<const android::Paint*>(paintValue);
    android::Paint withoutShader;
    if (!textures) { withoutShader = *paint; withoutShader.setShader(nullptr); paint = &withoutShader; }
    const auto blend = paint->getShader() ? SkBlendMode::kModulate : SkBlendMode::kDst;
    auto copy = SkVertices::MakeCopy(static_cast<SkVertices::VertexMode>(mode),count>>1,
        reinterpret_cast<const SkPoint*>(vertices),reinterpret_cast<const SkPoint*>(textures),
        reinterpret_cast<const SkColor*>(colors),indexCount,indices);
    canvas(value)->drawVertices(copy.get(),blend,*paint);
}
// ABI-INTEROP: CanvasJNI::drawMesh
extern "C" void native_graphics_canvas_draw_mesh(void* value, void* mesh, int32_t mode, const void* paint) {
    canvas(value)->drawMesh(*static_cast<const Mesh*>(mesh),
        SkBlender::Mode(static_cast<SkBlendMode>(mode)),*static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawGlyphs
extern "C" void native_graphics_canvas_draw_glyphs(void* value, const int32_t* ids, const float* positions,
        int32_t count, const void* font, const void* paint) {
    canvas(value)->drawGlyphs(*static_cast<const android::FontWrapper*>(font)->font.get(),
        ids,positions,count,*static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawTextRunChars
extern "C" void native_graphics_canvas_draw_text_run(void* value, const uint16_t* text, int32_t length,
        int32_t index, int32_t count, int32_t contextIndex, int32_t contextCount, float x, float y,
        int32_t bidi, const void* paintValue, void* measured) {
    auto* paint = static_cast<const android::Paint*>(paintValue);
    canvas(value)->drawText(text,length,index,count,contextIndex,contextCount,x,y,
        static_cast<minikin::Bidi>(bidi),*paint,paint->getAndroidTypeface(),static_cast<minikin::MeasuredText*>(measured));
}
// ABI-INTEROP: CanvasJNI::drawTextOnPathChars
extern "C" void native_graphics_canvas_draw_text_on_path(void* value, const uint16_t* text, int32_t count,
        const void* path, float x, float y, int32_t bidi, const void* paintValue) {
    auto* paint = static_cast<const android::Paint*>(paintValue);
    canvas(value)->drawTextOnPath(text,count,static_cast<minikin::Bidi>(bidi),*static_cast<const SkPath*>(path),
        x,y,*paint,paint->getAndroidTypeface());
}

// ABI-INTEROP: CanvasJNI::clipPath
extern "C" bool native_graphics_canvas_clip_path(void* value, const void* path, int32_t op) {
    const auto* nativePath = static_cast<const SkPath*>(path);
    switch (static_cast<SkRegion::Op>(op)) {
        case SkRegion::kDifference_Op:
        case SkRegion::kIntersect_Op: return canvas(value)->clipPath(nativePath,static_cast<SkClipOp>(op));
        case SkRegion::kReplace_Op: return canvas(value)->replaceClipPath_deprecated(nativePath);
        default: {
            ALOGW("Ignoring unsupported clip operation %d",op);
            SkRect clipBounds;
            return canvas(value)->getClipBounds(&clipBounds);
        }
    }
}
// ABI-INTEROP: CanvasJNI::quickRejectPath
extern "C" bool native_graphics_canvas_quick_reject_path(void* value, const void* path) {
    return canvas(value)->quickRejectPath(*static_cast<const SkPath*>(path));
}
// ABI-INTEROP: android_view_DisplayListCanvas_getMaxTextureSize
extern "C" int32_t native_graphics_canvas_max_texture_size() {
#ifdef __ANDROID__
    return android::uirenderer::renderthread::RenderProxy::maxTextureSize();
#else
    return 4096; // original Layoutlib branch, not a device capability substitute
#endif
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawTextureLayer
extern "C" void native_graphics_canvas_draw_texture_layer(void* value, void* layer) {
    canvas(value)->drawLayer(static_cast<android::uirenderer::DeferredLayerUpdater*>(layer));
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawCircleProps
extern "C" void native_graphics_canvas_draw_circle_properties(void* value, void* x, void* y,
        void* radius, void* paint) {
    using namespace android::uirenderer;
    canvas(value)->drawCircle(static_cast<CanvasPropertyPrimitive*>(x),static_cast<CanvasPropertyPrimitive*>(y),
        static_cast<CanvasPropertyPrimitive*>(radius),static_cast<CanvasPropertyPaint*>(paint));
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawRoundRectProps
extern "C" void native_graphics_canvas_draw_round_rect_properties(void* value, void* left, void* top,
        void* right, void* bottom, void* x, void* y, void* paint) {
    using namespace android::uirenderer;
    canvas(value)->drawRoundRect(static_cast<CanvasPropertyPrimitive*>(left),static_cast<CanvasPropertyPrimitive*>(top),
        static_cast<CanvasPropertyPrimitive*>(right),static_cast<CanvasPropertyPrimitive*>(bottom),
        static_cast<CanvasPropertyPrimitive*>(x),static_cast<CanvasPropertyPrimitive*>(y),static_cast<CanvasPropertyPaint*>(paint));
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawRippleProps
extern "C" void native_graphics_canvas_draw_ripple_properties(void* value, void* x, void* y, void* radius,
        void* paint, void* progress, void* phase, uint32_t color, void* effect) {
    using namespace android::uirenderer;
    const skiapipeline::RippleDrawableParams params {static_cast<CanvasPropertyPrimitive*>(x),
        static_cast<CanvasPropertyPrimitive*>(y),static_cast<CanvasPropertyPrimitive*>(radius),
        static_cast<CanvasPropertyPrimitive*>(progress),static_cast<CanvasPropertyPrimitive*>(phase),
        color,static_cast<CanvasPropertyPaint*>(paint),*static_cast<SkRuntimeShaderBuilder*>(effect)};
    canvas(value)->drawRipple(params);
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawWebViewFunctor
extern "C" void native_graphics_canvas_draw_webview_functor(void* value, int32_t functor) {
    canvas(value)->drawWebViewFunctor(functor);
}

// ABI-INTEROP: CanvasJNI::initRaster
extern "C" void* native_graphics_canvas_create_bitmap(void* peer) {
    SkBitmap bitmap;
    if (peer) native_bitmap_peer_bitmap(peer)->getSkBitmap(&bitmap);
    return Canvas::create_canvas(bitmap);
}
// ABI-INTEROP: CanvasJNI::setBitmap
extern "C" void native_graphics_canvas_set_bitmap(void* value, void* peer) {
    SkBitmap bitmap;
    if (peer) native_bitmap_peer_bitmap(peer)->getSkBitmap(&bitmap);
    canvas(value)->setBitmap(bitmap);
}
// ABI-INTEROP: CanvasJNI::isOpaque
extern "C" bool native_graphics_canvas_is_opaque(void* value) { return canvas(value)->isOpaque(); }
// ABI-INTEROP: CanvasJNI::getWidth
extern "C" int32_t native_graphics_canvas_width(void* value) { return canvas(value)->width(); }
// ABI-INTEROP: CanvasJNI::getHeight
extern "C" int32_t native_graphics_canvas_height(void* value) { return canvas(value)->height(); }
// ABI-INTEROP: CanvasJNI::save
extern "C" int32_t native_graphics_canvas_save(void* value, int32_t flags) {
    return canvas(value)->save(static_cast<android::SaveFlags::Flags>(flags));
}
// ABI-INTEROP: CanvasJNI::restore
extern "C" bool native_graphics_canvas_restore(void* value) {
    if (canvas(value)->getSaveCount() <= 1) return false;
    canvas(value)->restore(); return true;
}
// ABI-INTEROP: CanvasJNI::getSaveCount
extern "C" int32_t native_graphics_canvas_save_count(void* value) { return canvas(value)->getSaveCount(); }
// ABI-INTEROP: CanvasJNI::restoreToCount
extern "C" void native_graphics_canvas_restore_to_count(void* value, int32_t count) {
    canvas(value)->restoreToCount(count);
}
// ABI-INTEROP: CanvasJNI::saveLayer
extern "C" int32_t native_graphics_canvas_save_layer(void* value, const float* r, const void* paint) {
    return canvas(value)->saveLayer(r[0], r[1], r[2], r[3], static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::saveLayerAlpha
extern "C" int32_t native_graphics_canvas_save_layer_alpha(void* value, const float* r, int32_t alpha) {
    return canvas(value)->saveLayerAlpha(r[0], r[1], r[2], r[3], alpha);
}
// ABI-INTEROP: CanvasJNI::saveUnclippedLayer
extern "C" int32_t native_graphics_canvas_save_unclipped_layer(void* value, const int32_t* r) {
    return canvas(value)->saveUnclippedLayer(r[0], r[1], r[2], r[3]);
}
// ABI-INTEROP: CanvasJNI::restoreUnclippedLayer
extern "C" void native_graphics_canvas_restore_unclipped_layer(void* value, int32_t count, const void* paint) {
    canvas(value)->restoreUnclippedLayer(count, *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::getMatrix
extern "C" void native_graphics_canvas_get_matrix(void* value, uintptr_t matrix) {
    canvas(value)->getMatrix(reinterpret_cast<SkMatrix*>(matrix));
}
// ABI-INTEROP: CanvasJNI::setMatrix
extern "C" void native_graphics_canvas_set_matrix(void* value, uintptr_t matrix) {
    canvas(value)->setMatrix(matrix ? *reinterpret_cast<const SkMatrix*>(matrix) : SkMatrix::I());
}
// ABI-INTEROP: CanvasJNI::concat
extern "C" void native_graphics_canvas_concat(void* value, uintptr_t matrix) {
    canvas(value)->concat(*reinterpret_cast<const SkMatrix*>(matrix));
}
// ABI-INTEROP: CanvasJNI::translate
extern "C" void native_graphics_canvas_translate(void* value, float x, float y) { canvas(value)->translate(x, y); }
// ABI-INTEROP: CanvasJNI::scale
extern "C" void native_graphics_canvas_scale(void* value, float x, float y) { canvas(value)->scale(x, y); }
// ABI-INTEROP: CanvasJNI::rotate
extern "C" void native_graphics_canvas_rotate(void* value, float degrees) { canvas(value)->rotate(degrees); }
// ABI-INTEROP: CanvasJNI::skew
extern "C" void native_graphics_canvas_skew(void* value, float x, float y) { canvas(value)->skew(x, y); }
// ABI-INTEROP: CanvasJNI::clipRect
extern "C" bool native_graphics_canvas_clip_rect(void* value, const float* r, int32_t op) {
    if (op == SkRegion::kIntersect_Op || op == SkRegion::kDifference_Op)
        return canvas(value)->clipRect(r[0], r[1], r[2], r[3], static_cast<SkClipOp>(op));
    if (op == SkRegion::kReplace_Op)
        return canvas(value)->replaceClipRect_deprecated(r[0], r[1], r[2], r[3]);
    ALOGW("Ignoring unsupported clip operation %d", op);
    SkRect ignored;
    return canvas(value)->getClipBounds(&ignored);
}
// ABI-INTEROP: CanvasJNI::quickRejectRect
extern "C" bool native_graphics_canvas_quick_reject(void* value, const float* r) {
    return canvas(value)->quickRejectRect(r[0], r[1], r[2], r[3]);
}
// ABI-INTEROP: CanvasJNI::getClipBounds
extern "C" bool native_graphics_canvas_get_clip_bounds(void* value, int32_t* out) {
    SkRect bounds; bool result = canvas(value)->getClipBounds(&bounds);
    if (!result) bounds.setEmpty();
    SkIRect integer; bounds.round(&integer);
    out[0] = integer.left(); out[1] = integer.top(); out[2] = integer.right(); out[3] = integer.bottom();
    return result;
}
// ABI-INTEROP: CanvasJNI::drawColor
extern "C" void native_graphics_canvas_draw_color(void* value, uint32_t color, int32_t mode) {
    canvas(value)->drawColor(color, static_cast<SkBlendMode>(mode));
}
// ABI-INTEROP: CanvasJNI::freeCaches
extern "C" void native_graphics_canvas_free_caches() { SkGraphics::PurgeFontCache(); }
// ABI-INTEROP: CanvasJNI::freeTextLayoutCaches
extern "C" void native_graphics_canvas_free_text_layout_caches() { minikin::Layout::purgeCaches(); }

