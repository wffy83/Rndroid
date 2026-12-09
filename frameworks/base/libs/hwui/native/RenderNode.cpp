/* SPDX-License-Identifier: Apache-2.0 */
#define ATRACE_TAG ATRACE_TAG_VIEW
#include "include/native_hwui_render_node.h"

#include "RenderNode.h"
#include "hwui/Canvas.h"
#include "hwui/Paint.h"
#include "../jni/NativeBitmap.h"
#include "DamageAccumulator.h"
#include "Matrix.h"
#include "TreeInfo.h"
#include "pipeline/skia/SkiaRecordingCanvas.h"
#include "effects/StretchEffect.h"
#ifdef __ANDROID__
#include "renderthread/CanvasContext.h"
#endif
#include <utils/Trace.h>
#include <cmath>
#include <memory>
#include <SkPath.h>

using android::uirenderer::RenderNode;

// ABI-INTEROP: android_view_RenderNode_setLayerType
extern "C" bool native_render_node_set_layer_type(void* value, int32_t type) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().mutateLayerProperties().setType(
            static_cast<android::uirenderer::LayerType>(type))) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setLayerPaint
extern "C" bool native_render_node_set_layer_paint(void* value, const void* paint) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().mutateLayerProperties().setFromPaint(static_cast<const android::Paint*>(paint))) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_getTranslationX
extern "C" float native_render_node_get_translation_x(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getTranslationX();
}
// ABI-INTEROP: android_view_RenderNode_getTranslationY
extern "C" float native_render_node_get_translation_y(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getTranslationY();
}
// ABI-INTEROP: android_view_RenderNode_setTranslationZ
extern "C" bool native_render_node_set_translation_z(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setTranslationZ(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::TRANSLATION_Z | RenderNode::Z);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getRotation
extern "C" float native_render_node_get_rotation(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getRotation();
}
// ABI-INTEROP: android_view_RenderNode_setRotation
extern "C" bool native_render_node_set_rotation(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setRotation(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::ROTATION);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getRotationX
extern "C" float native_render_node_get_rotation_x(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getRotationX();
}
// ABI-INTEROP: android_view_RenderNode_setRotationX
extern "C" bool native_render_node_set_rotation_x(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setRotationX(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::ROTATION_X);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getRotationY
extern "C" float native_render_node_get_rotation_y(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getRotationY();
}
// ABI-INTEROP: android_view_RenderNode_setRotationY
extern "C" bool native_render_node_set_rotation_y(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setRotationY(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::ROTATION_Y);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getScaleX
extern "C" float native_render_node_get_scale_x(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getScaleX();
}
// ABI-INTEROP: android_view_RenderNode_setScaleX
extern "C" bool native_render_node_set_scale_x(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setScaleX(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::SCALE_X);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getScaleY
extern "C" float native_render_node_get_scale_y(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    return node->stagingProperties().getScaleY();
}
// ABI-INTEROP: android_view_RenderNode_setScaleY
extern "C" bool native_render_node_set_scale_y(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setScaleY(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::SCALE_Y);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getPivotX
extern "C" float native_render_node_get_pivot_x(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    return node->stagingProperties().getPivotX();
}
// ABI-INTEROP: android_view_RenderNode_setPivotX
extern "C" bool native_render_node_set_pivot_x(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setPivotX(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getPivotY
extern "C" float native_render_node_get_pivot_y(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    return node->stagingProperties().getPivotY();
}
// ABI-INTEROP: android_view_RenderNode_setPivotY
extern "C" bool native_render_node_set_pivot_y(void* value, float property) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setPivotY(property)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_isPivotExplicitlySet
extern "C" bool native_render_node_is_pivot_explicitly_set(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().isPivotExplicitlySet();
}
// ABI-INTEROP: android_view_RenderNode_setSpotShadowColor
extern "C" bool native_render_node_set_spot_shadow_color(void* value, int32_t color) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setSpotShadowColor(static_cast<SkColor>(color))) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setAmbientShadowColor
extern "C" bool native_render_node_set_ambient_shadow_color(void* value, int32_t color) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setAmbientShadowColor(static_cast<SkColor>(color))) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_setAllowForceDark
extern "C" bool native_render_node_set_force_dark_allowed(void* value, bool allow) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setAllowForceDark(allow)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_getWidth
extern "C" int32_t native_render_node_get_width(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getWidth();
}
// ABI-INTEROP: android_view_RenderNode_getHeight
extern "C" int32_t native_render_node_get_height(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getHeight();
}

// Same original RenderNode JNI staging mutations; no duplicated native state.
// ABI-INTEROP: android_view_RenderNode_setUsageHint
extern "C" void native_render_node_set_usage_hint(void* value, int32_t hint) {
    static_cast<RenderNode*>(value)->setUsageHint(static_cast<android::uirenderer::UsageHint>(hint));
}
// ABI-INTEROP: android_view_RenderNode_setProjectBackwards
extern "C" bool native_render_node_set_project_backwards(void* value, bool project) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setProjectBackwards(project)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setProjectionReceiver
extern "C" bool native_render_node_set_projection_receiver(void* value, bool receive) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setProjectionReceiver(receive)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setTranslationX
extern "C" bool native_render_node_set_translation_x(void* value, float translation) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setTranslationX(translation)) return false;
    node->setPropertyFieldsDirty(RenderNode::TRANSLATION_X | RenderNode::X);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setTranslationY
extern "C" bool native_render_node_set_translation_y(void* value, float translation) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setTranslationY(translation)) return false;
    node->setPropertyFieldsDirty(RenderNode::TRANSLATION_Y | RenderNode::Y);
    return true;
}

// ABI-INTEROP: CanvasJNI::setCompatibilityVersion
extern "C" void native_canvas_set_compatibility_version(int32_t apiLevel) {
    android::Canvas::setCompatibilityVersion(apiLevel);
}

// ABI-INTEROP: android_view_RenderNode_clearStretch
extern "C" bool native_render_node_clear_stretch(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    auto& stretch = node->mutateStagingProperties().mutateLayerProperties().mutableStretchEffect();
    if (stretch.isEmpty()) return false;
    stretch.setEmpty();
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setHasOverlappingRendering
extern "C" bool native_render_node_set_overlapping(void* value, bool overlapping) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setHasOverlappingRendering(overlapping)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_hasIdentityMatrix
extern "C" bool native_render_node_has_identity_matrix(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    return !node->stagingProperties().hasTransformMatrix();
}
// ABI-INTEROP: android_view_RenderNode_getTransformMatrix
extern "C" void native_render_node_get_matrix(void* value, uintptr_t matrix_handle) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    auto* destination = reinterpret_cast<SkMatrix*>(matrix_handle);
    const auto* matrix = node->stagingProperties().getTransformMatrix();
    if (matrix) *destination = *matrix;
    else destination->setIdentity();
}
// ABI-INTEROP: android_view_RenderNode_getInverseTransformMatrix
extern "C" void native_render_node_get_inverse_matrix(void* value, uintptr_t matrix_handle) {
    native_render_node_get_matrix(value, matrix_handle);
    auto* matrix = reinterpret_cast<SkMatrix*>(matrix_handle);
    if (!matrix->invert(matrix)) matrix->setIdentity();
}
// ABI-INTEROP: android_view_RenderNode_getTransformMatrix, SkMatrixGlue::mapPoints
extern "C" void native_render_node_map_points(void* value, float* points, size_t count) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    const auto* matrix = node->stagingProperties().getTransformMatrix();
    if (matrix) {
        matrix->mapPoints(reinterpret_cast<SkPoint*>(points),
                          reinterpret_cast<const SkPoint*>(points), count);
    }
}
// ABI-INTEROP: android_view_RenderNode_getTransformMatrix, SkMatrixGlue::mapRect__RectFRectF
extern "C" void native_render_node_map_rect(void* value, float* rectangle) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().updateMatrix();
    const auto* matrix = node->stagingProperties().getTransformMatrix();
    if (matrix) {
        auto rect = SkRect::MakeLTRB(rectangle[0], rectangle[1], rectangle[2], rectangle[3]);
        matrix->mapRect(&rect);
        rectangle[0] = rect.left(); rectangle[1] = rect.top();
        rectangle[2] = rect.right(); rectangle[3] = rect.bottom();
    }
}
namespace {
// Original PositionListenerTrampoline, replacing only the JNI calls/WeakReference.
// Transform, stretch, rounding, previous-position and update gates stay on HWUI.
class NativePositionListener final : public RenderNode::PositionListener {
public:
    explicit NativePositionListener(const NativeRenderNodePositionCallbacks& callback)
            : mCallback(callback) { mCallback.retain(mCallback.context); }
    ~NativePositionListener() override { releaseCallback(); }
    void onPositionUpdated(RenderNode& node, const android::uirenderer::TreeInfo& info,
                           android::uirenderer::CallbackResult& callbackResult) override {
        using namespace android::uirenderer;
        if (!mCallback.context || !info.updateWindowPositions) return;
        Matrix4 transform;
        info.damageAccumulator->computeCurrentTransform(&transform);
        const auto& props = node.properties();
        Rect bounds(props.getWidth(), props.getHeight());
        const bool useStretchShader =
                Properties::getStretchEffectBehavior() != StretchEffectBehavior::UniformScale;
        transform.mapRect(bounds);
        const bool hasStretch = useStretchShader && info.stretchEffectCount;
        if (hasStretch) handleStretchEffect(info, bounds, callbackResult);
        if (transform.isPureTranslate() && !hasStretch) {
            bounds.snapGeometryToPixelBoundaries(false);
        } else {
            bounds.roundOut();
        }
        if (mPreviousPosition == bounds) return;
        mPreviousPosition = bounds;
        ATRACE_NAME("Update SurfaceView position");
#ifdef __ANDROID__
        if (mCallback.context) {
            void* failure = nullptr;
            const bool keep = mCallback.changed(mCallback.context, info.canvasContext.getFrameNumber(),
                    bounds.left, bounds.top, bounds.right, bounds.bottom, &failure);
            if (!keep) releaseCallback();
            if (failure) callbackResult = CallbackResult(
                    failure, mCallback.release_error, mCallback.report_error);
        }
#endif
    }
    void onPositionLost(RenderNode&, const android::uirenderer::TreeInfo* info,
                        android::uirenderer::CallbackResult& result) override {
        if (!mCallback.context || (info && !info->updateWindowPositions)) return;
        if (mPreviousPosition.isEmpty()) return;
        mPreviousPosition.setEmpty();
        ATRACE_NAME("SurfaceView position lost");
#ifdef __ANDROID__
        void* failure = nullptr;
        const bool keep = mCallback.lost(mCallback.context,
                info ? info->canvasContext.getFrameNumber() : 0, &failure);
        if (!keep) releaseCallback();
        if (failure) result = android::uirenderer::CallbackResult(
                failure, mCallback.release_error, mCallback.report_error);
#endif
    }
private:
    void handleStretchEffect(const android::uirenderer::TreeInfo& info,
                             android::uirenderer::Rect& bounds,
                             android::uirenderer::CallbackResult& callbackResult) {
        using namespace android::uirenderer;
        const auto result = info.damageAccumulator->findNearestStretchEffect();
        const StretchEffect* effect = result.stretchEffect;
        if (!effect) return;
        const auto& direction = effect->getStretchDirection();
        const auto stretchX = direction.x();
        const auto stretchY = direction.y();
        const auto childScaleX = 1 + result.parentBounds.width() * std::abs(stretchX) / bounds.getWidth();
        const auto childScaleY = 1 + result.parentBounds.height() * std::abs(stretchY) / bounds.getHeight();
        const auto pivotX = stretchX > 0 ? bounds.left : bounds.right;
        const auto pivotY = stretchY > 0 ? bounds.top : bounds.bottom;
        SkMatrix matrix;
        matrix.setScale(childScaleX, childScaleY, pivotX, pivotY);
        const auto source = SkRect::MakeLTRB(bounds.left, bounds.top, bounds.right, bounds.bottom);
        SkRect mapped;
        matrix.mapRect(&mapped, source);
        bounds.left = mapped.left(); bounds.top = mapped.top();
        bounds.right = mapped.right(); bounds.bottom = mapped.bottom();
        if (Properties::getStretchEffectBehavior() == StretchEffectBehavior::Shader) {
#ifdef __ANDROID__
            NativeRenderNodeStretchUpdate update { result.width, result.height, direction.fX,
                direction.fY, effect->maxStretchAmountX, effect->maxStretchAmountY,
                bounds.left, bounds.top, bounds.right, bounds.bottom };
            void* failure = nullptr;
            const bool keep = mCallback.stretch(mCallback.context,
                    info.canvasContext.getFrameNumber(), &update, &failure);
            if (!keep) releaseCallback();
            if (failure) callbackResult = CallbackResult(
                    failure, mCallback.release_error, mCallback.report_error);
#endif
        }
    }
    void releaseCallback() {
        if (mCallback.context) {
            const void* context = mCallback.context;
            mCallback.context = nullptr;
            mCallback.release(context);
        }
    }
    NativeRenderNodePositionCallbacks mCallback;
    android::uirenderer::Rect mPreviousPosition;
};
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
extern "C" void native_render_node_request_position_updates(
        void* value, const NativeRenderNodePositionCallbacks* callback) {
    static_cast<RenderNode*>(value)->setPositionListener(new NativePositionListener(*callback));
}
// ABI-INTEROP: android_view_RenderNode_setAnimationMatrix
extern "C" bool native_render_node_clear_animation_matrix(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setAnimationMatrix(nullptr)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_isValid
extern "C" bool native_render_node_has_display_list(void* value) {
    return static_cast<RenderNode*>(value)->isValid();
}
// ABI-INTEROP: android_view_DisplayListCanvas_createDisplayListCanvas
extern "C" void* native_recording_canvas_create(void* node, int32_t width, int32_t height) {
    return android::Canvas::create_recording_canvas(width, height, static_cast<RenderNode*>(node));
}
// ABI-INTEROP: android_view_DisplayListCanvas_resetDisplayListCanvas
extern "C" void native_recording_canvas_reset(void* value, void* node, int32_t width, int32_t height) {
    static_cast<android::Canvas*>(value)->resetRecording(width, height, static_cast<RenderNode*>(node));
}
// ABI-INTEROP: CanvasJNI::getNativeFinalizer
extern "C" void* native_recording_canvas_release(void* value) {
    // This exact producer is Canvas::create_recording_canvas, always the same
    // SkiaRecordingCanvas. Raster Canvas uses its independent original finalizer.
    auto* canvas = static_cast<android::uirenderer::skiapipeline::SkiaRecordingCanvas*>(value);
    android::uirenderer::CallbackResult result;
    canvas->retire(result);
    delete canvas;
    return result.take();
}
// ABI-INTEROP: android_view_DisplayListCanvas_finishRecording
extern "C" void* native_recording_canvas_finish(void* value, void* node,
                                              void* const* bitmapPeers, size_t count) {
    android::uirenderer::CallbackResult result;
    auto* canvas = static_cast<android::uirenderer::skiapipeline::SkiaRecordingCanvas*>(value);
    auto list = canvas->finishRecording();
    android::uirenderer::skiapipeline::SkiaDisplayList::BitmapPixelMutexes mutexes;
    mutexes.reserve(count);
    for (size_t i = 0; i < count; ++i) {
        if (auto mutex = native_bitmap_peer_pixel_mutex(bitmapPeers[i])) {
            mutexes.push_back(std::move(mutex));
        }
    }
    list->setBitmapPixelMutexes(std::move(mutexes));
    static_cast<RenderNode*>(node)->setStagingDisplayList(
            android::uirenderer::DisplayList(std::move(list)), result);
    return result.take();
}
// ABI-INTEROP: CanvasJNI::save
extern "C" int32_t native_recording_canvas_save(void* value, int32_t flags) {
    return static_cast<android::Canvas*>(value)->save(static_cast<android::SaveFlags::Flags>(flags));
}
// ABI-INTEROP: CanvasJNI::restore
extern "C" bool native_recording_canvas_restore(void* value) {
    auto* canvas = static_cast<android::Canvas*>(value);
    if (canvas->getSaveCount() <= 1) return false;
    canvas->restore();
    return true;
}
// ABI-INTEROP: CanvasJNI::getClipBounds
extern "C" bool native_recording_canvas_get_clip_bounds(void* value, int32_t* output) {
    SkRect bounds;
    const bool result = static_cast<android::Canvas*>(value)->getClipBounds(&bounds);
    if (!result) bounds.setEmpty();
    SkIRect integerBounds;
    bounds.round(&integerBounds);
    output[0] = integerBounds.fLeft;
    output[1] = integerBounds.fTop;
    output[2] = integerBounds.fRight;
    output[3] = integerBounds.fBottom;
    return result;
}
// ABI-INTEROP: CanvasJNI::drawTextString
extern "C" void native_recording_canvas_draw_text(void* value, const uint16_t* text, size_t length,
        float x, float y, int32_t bidiFlags, const void* paintValue) {
    const auto* paint = static_cast<const android::Paint*>(paintValue);
    static_cast<android::Canvas*>(value)->drawText(text, length, 0, length, 0, length, x, y,
            static_cast<minikin::Bidi>(bidiFlags), *paint, paint->getAndroidTypeface(), nullptr);
}
// ABI-INTEROP: CanvasJNI::restoreToCount
extern "C" void native_recording_canvas_restore_to_count(void* value, int32_t count) {
    static_cast<android::Canvas*>(value)->restoreToCount(count);
}
// ABI-INTEROP: CanvasJNI::translate
extern "C" void native_recording_canvas_translate(void* value, float dx, float dy) {
    static_cast<android::Canvas*>(value)->translate(dx, dy);
}
// ABI-INTEROP: CanvasJNI::scale
extern "C" void native_recording_canvas_scale(void* value, float sx, float sy) {
    static_cast<android::Canvas*>(value)->scale(sx, sy);
}
// ABI-INTEROP: CanvasJNI::clipRect
extern "C" bool native_recording_canvas_clip_rect(void* value, float left, float top, float right, float bottom) {
    return static_cast<android::Canvas*>(value)->clipRect(left, top, right, bottom, SkClipOp::kIntersect);
}
// ABI-INTEROP: CanvasJNI::quickRejectRect
extern "C" bool native_recording_canvas_quick_reject(void* value, float left, float top, float right, float bottom) {
    return static_cast<android::Canvas*>(value)->quickRejectRect(left, top, right, bottom);
}
// ABI-INTEROP: CanvasJNI::drawColor
extern "C" void native_recording_canvas_draw_color(void* value, uint32_t color) {
    static_cast<android::Canvas*>(value)->drawColor(color, SkBlendMode::kSrcOver);
}
// ABI-INTEROP: CanvasJNI::drawRect
extern "C" void native_recording_canvas_draw_rect(void* value, float left, float top, float right, float bottom,
                                                const void* paint) {
    static_cast<android::Canvas*>(value)->drawRect(left, top, right, bottom,
                                                *static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: CanvasJNI::drawBitmapRect
extern "C" void native_recording_canvas_draw_bitmap_rect(void* value, void* peer,
        float srcLeft, float srcTop, float srcRight, float srcBottom,
        float dstLeft, float dstTop, float dstRight, float dstBottom,
        int32_t screenDensity, int32_t bitmapDensity) {
    auto* canvas = static_cast<android::Canvas*>(value);
    auto& bitmap = *native_bitmap_peer_bitmap(peer);
    if (screenDensity != 0 && screenDensity != bitmapDensity) {
        // Original CanvasJNI creates the null-Paint filtered local only here.
        android::Paint filteredPaint;
        filteredPaint.setFilterBitmap(true);
        canvas->drawBitmap(bitmap, srcLeft, srcTop, srcRight, srcBottom,
                           dstLeft, dstTop, dstRight, dstBottom, &filteredPaint);
    } else {
        canvas->drawBitmap(bitmap, srcLeft, srcTop, srcRight, srcBottom,
                           dstLeft, dstTop, dstRight, dstBottom, nullptr);
    }
}
// ABI-INTEROP: android_view_DisplayListCanvas_enableZ
extern "C" void native_recording_canvas_enable_z(void* value, bool enabled) {
    static_cast<android::Canvas*>(value)->enableZ(enabled);
}
// ABI-INTEROP: android_view_DisplayListCanvas_drawRenderNode
extern "C" void native_recording_canvas_draw_render_node(void* value, void* node) {
    static_cast<android::Canvas*>(value)->drawRenderNode(static_cast<RenderNode*>(node));
}

// ABI-INTEROP: android_view_RenderNode_setLeftTopRightBottom
extern "C" bool native_render_node_set_bounds(void* value, int32_t left, int32_t top,
                                             int32_t right, int32_t bottom) {
    auto* node = static_cast<RenderNode*>(value);
    if (node->mutateStagingProperties().setLeftTopRightBottom(left, top, right, bottom)) {
        node->setPropertyFieldsDirty(RenderNode::X | RenderNode::Y);
        return true;
    }
    return false;
}

// ABI-INTEROP: android_view_RenderNode_offsetTopAndBottom
extern "C" bool native_render_node_offset_top_bottom(void* value, int32_t offset) {
    auto* node = static_cast<RenderNode*>(value);
    if (node->mutateStagingProperties().offsetTopBottom(offset)) {
        node->setPropertyFieldsDirty(RenderNode::Y);
        return true;
    }
    return false;
}
// ABI-INTEROP: android_view_RenderNode_offsetLeftAndRight
extern "C" bool native_render_node_offset_left_right(void* value, int32_t offset) {
    auto* node = static_cast<RenderNode*>(value);
    if (node->mutateStagingProperties().offsetLeftRight(offset)) {
        node->setPropertyFieldsDirty(RenderNode::X);
        return true;
    }
    return false;
}

extern "C" {
// Public constructor's resident original allocation finalizer, not an exported private helper.
// API: C:android.graphics.RenderNode#<init>(String)
static void* native_render_node_constructor_release(void* value, bool retireFields) {
    auto* node = static_cast<RenderNode*>(value);
    android::uirenderer::CallbackResult result;
    if (retireFields) node->retireNativeFields(result);
    node->decStrong(0);
    return result.take();
}

// API: C:android.graphics.RenderNode#<init>(String)
NativeRenderNodeInstance native_render_node_new(
        const uint16_t* name, size_t length, bool present) {
    auto* node = new RenderNode();
    node->incStrong(0);
    if (present) {
        // Original GetStringUTFChars encoding in this API-34 tree: long NUL, four-byte
        // surrogate pairs, and unchanged unpaired surrogates (jni_internal.cc148-168).
        // This only translates this constructor's String value, with no ART/VM dependency.
        auto convert = [&](auto append) {
            for (size_t i = 0; i < length; ++i) {
                uint32_t value = name[i];
                if (value >= 0xd800 && value <= 0xdbff && i + 1 < length
                        && name[i + 1] >= 0xdc00 && name[i + 1] <= 0xdfff) {
                    value = 0x10000 + ((value - 0xd800) << 10) + (name[++i] - 0xdc00);
                }
                if (value != 0 && value < 0x80) {
                    append(static_cast<char>(value));
                } else if (value < 0x800) {
                    append(static_cast<char>(0xc0 | (value >> 6)));
                    append(static_cast<char>(0x80 | (value & 0x3f)));
                } else if (value < 0x10000) {
                    append(static_cast<char>(0xe0 | (value >> 12)));
                    append(static_cast<char>(0x80 | ((value >> 6) & 0x3f)));
                    append(static_cast<char>(0x80 | (value & 0x3f)));
                } else {
                    append(static_cast<char>(0xf0 | (value >> 18)));
                    append(static_cast<char>(0x80 | ((value >> 12) & 0x3f)));
                    append(static_cast<char>(0x80 | ((value >> 6) & 0x3f)));
                    append(static_cast<char>(0x80 | (value & 0x3f)));
                }
            }
        };
        size_t byte_count = 0;
        convert([&](char) { ++byte_count; });
        // As in original GetStringUTFChars, bionic new aborts on allocation failure;
        // this is not an errno-classified Throwable or nullable native construction.
        std::unique_ptr<char[]> text(new char[byte_count + 1]);
        char* output = text.get();
        convert([&](char value) { *output++ = value; });
        *output = '\0';
        node->setName(text.get());
        // ReleaseStringUTFChars is the same array release, after setName.
    }
    return {node, native_render_node_constructor_release, RenderNode::bindNativeData};
}

// API: M:android.graphics.RenderNode#getElevation()
float native_render_node_get_elevation(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getElevation();
}

// ABI-INTEROP: android_view_RenderNode_discardDisplayList
void* native_render_node_discard_display_list(void* value) {
    android::uirenderer::CallbackResult result;
    static_cast<RenderNode*>(value)->discardStagingDisplayList(result);
    return result.take();
}
// ABI-INTEROP: android_view_RenderNode_forceEndAnimators
void native_render_node_force_end_animators(void* value) {
    static_cast<RenderNode*>(value)->animators().forceEndAnimators();
}

// API: M:android.graphics.RenderNode#getTranslationZ()
float native_render_node_get_translation_z(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getTranslationZ();
}

// API: M:android.graphics.RenderNode#setElevation(float)
bool native_render_node_set_elevation(void* value, float elevation) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setElevation(elevation)) return false;
    node->setPropertyFieldsDirty(RenderNode::Z);
    return true;
}

// API: M:android.graphics.RenderNode#getClipToOutline()
bool native_render_node_get_clip_to_outline(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getOutline().getShouldClip();
}

// API: M:android.graphics.RenderNode#setClipToOutline(boolean)
bool native_render_node_set_clip_to_outline(void* value, bool clip) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().mutableOutline().setShouldClip(clip);
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// API: M:android.graphics.RenderNode#setAlpha(float)
bool native_render_node_set_alpha(void* value, float alpha) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setAlpha(alpha)) return false;
    node->setPropertyFieldsDirty(RenderNode::ALPHA);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_setClipToBounds
bool native_render_node_set_clip_to_bounds(void* value, bool clip) {
    auto* node = static_cast<RenderNode*>(value);
    if (!node->mutateStagingProperties().setClipToBounds(clip)) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_setClipBounds, android_view_RenderNode_setClipBoundsEmpty
__attribute__((visibility("default"))) bool native_render_node_set_clip_rect(void* value,
        bool present, int32_t left, int32_t top, int32_t right, int32_t bottom) {
    auto* node = static_cast<RenderNode*>(value);
    const bool changed = present
            ? node->mutateStagingProperties().setClipBounds(
                    android::uirenderer::Rect(left, top, right, bottom))
            : node->mutateStagingProperties().setClipBoundsEmpty();
    if (!changed) return false;
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_setOutlineNone
bool native_render_node_set_outline_none(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().mutableOutline().setNone();
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setOutlineEmpty
bool native_render_node_set_outline_empty(void* value) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().mutableOutline().setEmpty();
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
// ABI-INTEROP: android_view_RenderNode_setOutlinePath
__attribute__((visibility("default"))) bool native_render_node_set_outline_path(
        void* value, void* path, float alpha) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().mutableOutline().setPath(static_cast<SkPath*>(path), alpha);
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}

// ABI-INTEROP: android_view_RenderNode_setOutlineRoundRect
bool native_render_node_set_outline_round_rect(void* value, int32_t left, int32_t top,
        int32_t right, int32_t bottom, float radius, float alpha) {
    auto* node = static_cast<RenderNode*>(value);
    node->mutateStagingProperties().mutableOutline().setRoundRect(
            left, top, right, bottom, radius, alpha);
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
}

// ABI-INTEROP: android_view_RenderNode_getLeft
extern "C" int32_t native_render_node_get_left(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getLeft();
}
// ABI-INTEROP: android_view_RenderNode_getTop
extern "C" int32_t native_render_node_get_top(void* value) {
    return static_cast<RenderNode*>(value)->stagingProperties().getTop();
}
// ABI-INTEROP: android_view_RenderNode_stretch
extern "C" bool native_render_node_stretch(void* value, float x, float y, float width, float height) {
    auto* node = static_cast<RenderNode*>(value);
    android::uirenderer::StretchEffect effect({.fX = x, .fY = y}, width, height);
    node->mutateStagingProperties().mutateLayerProperties().mutableStretchEffect().mergeWith(effect);
    node->setPropertyFieldsDirty(RenderNode::GENERIC);
    return true;
}
