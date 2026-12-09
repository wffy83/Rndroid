// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_drawable/drawable_bridge.h"

#include <androidfw/ResourceTypes.h>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "include/android/SkAnimatedImage.h"
#include "include/codec/SkAndroidCodec.h"
#include "include/codec/SkCodec.h"
#include "include/core/SkBitmap.h"
#include "include/core/SkCanvas.h"
#include "include/core/SkColor.h"
#include "include/core/SkColorFilter.h"
#include "include/core/SkColorSpace.h"
#include "include/core/SkData.h"
#include "include/core/SkImage.h"
#include "include/core/SkPaint.h"
#include "include/core/SkPath.h"
#include "include/core/SkPathEffect.h"
#include "include/core/SkPathMeasure.h"
#include "include/core/SkPngChunkReader.h"
#include "include/core/SkPoint.h"
#include "include/core/SkRRect.h"
#include "include/core/SkRect.h"
#include "include/core/SkRefCnt.h"
#include "include/core/SkSamplingOptions.h"
#include "include/core/SkStream.h"
#include "include/effects/SkDashPathEffect.h"
#include "include/effects/SkGradientShader.h"
#include "include/encode/SkPngEncoder.h"
#include "include/utils/SkParsePath.h"

using android::Res_png_9patch;

struct NativeDrawableSurface {
    SkBitmap bitmap;
    std::unique_ptr<SkCanvas> canvas;
};

struct NativeDrawableImage {
    SkBitmap bitmap;
    sk_sp<SkAnimatedImage> animated;
    std::vector<uint8_t> nine_patch;
    std::vector<int32_t> frame_durations;
    int32_t frame_count = 1;
    int32_t repetition_count = 0;
};

namespace {

bool Fail(char* buffer, size_t size, const char* message) {
    if (buffer != nullptr && size > 0) {
        std::snprintf(buffer, size, "%s", message);
    }
    return false;
}

template <typename T>
T* FailPointer(char* buffer, size_t size, const char* message) {
    Fail(buffer, size, message);
    return nullptr;
}

SkRect ToSkRect(NativeDrawableRect rect) {
    return SkRect::MakeLTRB(rect.left, rect.top, rect.right, rect.bottom);
}

SkPaint ToSkPaint(const NativeDrawablePaint* input) {
    SkPaint paint;
    if (input == nullptr) {
        return paint;
    }
    paint.setColor(input->color);
    paint.setAlpha(input->alpha);
    paint.setAntiAlias(input->anti_alias);
    paint.setStrokeWidth(input->stroke_width);
    paint.setStrokeMiter(input->stroke_miter);
    if (input->dash_width > 0.0f && input->dash_gap > 0.0f) {
        const SkScalar intervals[] = {input->dash_width, input->dash_gap};
        paint.setPathEffect(SkDashPathEffect::Make(intervals, 2, 0.0f));
    }
    paint.setStyle(input->style == 1 ? SkPaint::kStroke_Style : SkPaint::kFill_Style);
    switch (input->stroke_cap) {
        case 1:
            paint.setStrokeCap(SkPaint::kRound_Cap);
            break;
        case 2:
            paint.setStrokeCap(SkPaint::kSquare_Cap);
            break;
        default:
            paint.setStrokeCap(SkPaint::kButt_Cap);
            break;
    }
    switch (input->stroke_join) {
        case 1:
            paint.setStrokeJoin(SkPaint::kRound_Join);
            break;
        case 2:
            paint.setStrokeJoin(SkPaint::kBevel_Join);
            break;
        default:
            paint.setStrokeJoin(SkPaint::kMiter_Join);
            break;
    }
    return paint;
}

bool DrawVectorPath(NativeDrawableSurface* surface, SkPath path, float trim_start, float trim_end,
                    float trim_offset, uint8_t fill_type, const NativeDrawablePaint* input,
                    char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr || input == nullptr || !std::isfinite(trim_start) ||
        !std::isfinite(trim_end) || !std::isfinite(trim_offset)) {
        return Fail(error_buffer, error_buffer_size, "invalid vector path draw arguments");
    }
    if (trim_start != 0.0f || trim_end != 1.0f) {
        SkPath trimmed;
        if (trim_start != trim_end) {
            SkPathMeasure measure(path, false);
            const float length = measure.getLength();
            const float start = length * std::fmod(trim_start + trim_offset, 1.0f);
            const float end = length * std::fmod(trim_end + trim_offset, 1.0f);
            if (start > end) {
                measure.getSegment(start, length, &trimmed, true);
                if (end > 0.0f) measure.getSegment(0.0f, end, &trimmed, true);
            } else {
                measure.getSegment(start, end, &trimmed, true);
            }
        }
        path = std::move(trimmed);
    }
    path.setFillType(static_cast<SkPathFillType>(fill_type));
    surface->canvas->drawPath(path, ToSkPaint(input));
    return true;
}

class PatchPeeker final : public SkPngChunkReader {
public:
    bool readChunk(const char tag[], const void* data, size_t length) override {
        if (std::strcmp(tag, "npTc") != 0 || length < sizeof(Res_png_9patch)) {
            return true;
        }
        auto* serialized = static_cast<const Res_png_9patch*>(data);
        if (serialized->serializedSize() != length) {
            valid_ = false;
            return false;
        }
        patch_.assign(static_cast<const uint8_t*>(data),
                      static_cast<const uint8_t*>(data) + length);
        Res_png_9patch::deserialize(patch_.data());
        reinterpret_cast<Res_png_9patch*>(patch_.data())->fileToDevice();
        return true;
    }

    bool valid() const { return valid_; }
    const std::vector<uint8_t>& patch() const { return patch_; }

private:
    bool valid_ = true;
    std::vector<uint8_t> patch_;
};

const SkBitmap* CurrentBitmap(const NativeDrawableImage* image, SkBitmap* storage) {
    if (image->animated == nullptr) {
        return &image->bitmap;
    }
    auto frame = image->animated->getCurrentFrame();
    if (frame == nullptr || !frame->asLegacyBitmap(storage)) {
        return nullptr;
    }
    return storage;
}

bool ValidateGradient(const uint32_t* colors, const float* positions, size_t count,
                      char* error_buffer, size_t error_buffer_size) {
    if (colors == nullptr || count < 2 ||
        count > static_cast<size_t>(std::numeric_limits<int>::max())) {
        return Fail(error_buffer, error_buffer_size, "gradient requires at least two colors");
    }
    if (positions != nullptr) {
        float previous = 0.0f;
        for (size_t index = 0; index < count; ++index) {
            if (!std::isfinite(positions[index]) || positions[index] < 0.0f ||
                positions[index] > 1.0f || (index > 0 && positions[index] < previous)) {
                return Fail(error_buffer, error_buffer_size, "gradient positions are invalid");
            }
            previous = positions[index];
        }
    }
    return true;
}

void DrawGradientGeometry(SkCanvas* canvas, NativeDrawableRect rect, uint8_t shape,
                          const float* radii, float inner_radius, float thickness,
                          const SkPaint& paint) {
    const SkRect native_rect = ToSkRect(rect);
    switch (shape) {
        case 1:
            canvas->drawOval(native_rect, paint);
            break;
        case 2: {
            SkPaint line_paint = paint;
            line_paint.setStyle(SkPaint::kStroke_Style);
            line_paint.setStrokeWidth(std::max(1.0f, paint.getStrokeWidth()));
            canvas->drawLine(native_rect.left(), native_rect.centerY(), native_rect.right(),
                             native_rect.centerY(), line_paint);
            break;
        }
        case 3: {
            const float center_x = native_rect.centerX();
            const float center_y = native_rect.centerY();
            SkPath path;
            path.setFillType(SkPathFillType::kEvenOdd);
            path.addCircle(center_x, center_y, inner_radius + thickness);
            path.addCircle(center_x, center_y, inner_radius);
            canvas->drawPath(path, paint);
            break;
        }
        default:
            if (radii != nullptr) {
                SkVector corners[4] = {{radii[0], radii[1]},
                                       {radii[2], radii[3]},
                                       {radii[4], radii[5]},
                                       {radii[6], radii[7]}};
                SkRRect rounded;
                rounded.setRectRadii(native_rect, corners);
                canvas->drawRRect(rounded, paint);
            } else {
                canvas->drawRect(native_rect, paint);
            }
            break;
    }
}

} // namespace

extern "C" NativeDrawableSurface* native_drawable_surface_create(int32_t width, int32_t height,
                                                                 char* error_buffer,
                                                                 size_t error_buffer_size) {
    if (width <= 0 || height <= 0 || width > 32768 || height > 32768) {
        return FailPointer<NativeDrawableSurface>(error_buffer, error_buffer_size,
                                                  "invalid drawable surface dimensions");
    }
    auto surface = std::make_unique<NativeDrawableSurface>();
    const SkImageInfo info = SkImageInfo::Make(width, height, kN32_SkColorType, kPremul_SkAlphaType,
                                               SkColorSpace::MakeSRGB());
    if (!surface->bitmap.tryAllocPixels(info)) {
        return FailPointer<NativeDrawableSurface>(error_buffer, error_buffer_size,
                                                  "failed to allocate drawable surface");
    }
    surface->bitmap.eraseColor(SK_ColorTRANSPARENT);
    surface->canvas = std::make_unique<SkCanvas>(surface->bitmap);
    return surface.release();
}

extern "C" void native_drawable_surface_destroy(NativeDrawableSurface* surface) {
    delete surface;
}

extern "C" void native_drawable_surface_clear(NativeDrawableSurface* surface, uint32_t color) {
    if (surface != nullptr) surface->canvas->clear(color);
}

extern "C" int32_t native_drawable_surface_save(NativeDrawableSurface* surface) {
    return surface == nullptr ? 0 : surface->canvas->save();
}

extern "C" int32_t native_drawable_surface_save_layer_alpha(NativeDrawableSurface* surface,
                                                            uint8_t alpha) {
    if (surface == nullptr) return 0;
    SkPaint paint;
    paint.setAlpha(alpha);
    return surface->canvas->saveLayer(nullptr, &paint);
}

extern "C" int32_t native_drawable_surface_save_layer_tint(NativeDrawableSurface* surface,
                                                           uint8_t alpha, bool has_tint,
                                                           uint32_t tint, int32_t tint_mode) {
    if (surface == nullptr) return 0;
    SkPaint paint;
    paint.setAlpha(alpha);
    if (has_tint) {
        SkBlendMode mode;
        switch (tint_mode) {
            case 3:
                mode = SkBlendMode::kSrcOver;
                break;
            case 9:
                mode = SkBlendMode::kSrcATop;
                break;
            case 14:
                mode = SkBlendMode::kModulate;
                break;
            case 15:
                mode = SkBlendMode::kScreen;
                break;
            case 16:
                mode = SkBlendMode::kPlus;
                break;
            case 5:
            default:
                mode = SkBlendMode::kSrcIn;
                break;
        }
        paint.setColorFilter(SkColorFilters::Blend(tint, mode));
    }
    return surface->canvas->saveLayer(nullptr, &paint);
}

extern "C" void native_drawable_surface_restore_to_count(NativeDrawableSurface* surface,
                                                         int32_t count) {
    if (surface != nullptr && count > 0) surface->canvas->restoreToCount(count);
}

extern "C" void native_drawable_surface_translate(NativeDrawableSurface* surface, float x,
                                                  float y) {
    if (surface != nullptr) surface->canvas->translate(x, y);
}

extern "C" void native_drawable_surface_scale(NativeDrawableSurface* surface, float x, float y,
                                              float pivot_x, float pivot_y) {
    if (surface == nullptr) return;
    surface->canvas->translate(pivot_x, pivot_y);
    surface->canvas->scale(x, y);
    surface->canvas->translate(-pivot_x, -pivot_y);
}

extern "C" void native_drawable_surface_rotate(NativeDrawableSurface* surface, float degrees,
                                               float pivot_x, float pivot_y) {
    if (surface != nullptr) surface->canvas->rotate(degrees, pivot_x, pivot_y);
}

extern "C" bool native_drawable_surface_clip_rect(NativeDrawableSurface* surface,
                                                  NativeDrawableRect rect) {
    if (surface == nullptr) return false;
    surface->canvas->clipRect(ToSkRect(rect), true);
    return true;
}

extern "C" bool native_drawable_surface_clip_path(NativeDrawableSurface* surface,
                                                  const char* svg_path, uint8_t fill_type) {
    if (surface == nullptr || svg_path == nullptr) return false;
    SkPath path;
    if (!SkParsePath::FromSVGString(svg_path, &path)) return false;
    path.setFillType(static_cast<SkPathFillType>(fill_type));
    surface->canvas->clipPath(path, true);
    return true;
}

extern "C" void native_drawable_surface_draw_rect(NativeDrawableSurface* surface,
                                                  NativeDrawableRect rect,
                                                  const NativeDrawablePaint* paint) {
    if (surface != nullptr) surface->canvas->drawRect(ToSkRect(rect), ToSkPaint(paint));
}

extern "C" void native_drawable_surface_draw_oval(NativeDrawableSurface* surface,
                                                  NativeDrawableRect rect,
                                                  const NativeDrawablePaint* paint) {
    if (surface != nullptr) surface->canvas->drawOval(ToSkRect(rect), ToSkPaint(paint));
}

extern "C" void native_drawable_surface_draw_round_rect(NativeDrawableSurface* surface,
                                                        NativeDrawableRect rect, const float* radii,
                                                        const NativeDrawablePaint* paint) {
    if (surface == nullptr || radii == nullptr) return;
    SkVector corners[4] = {{radii[0], radii[1]},
                           {radii[2], radii[3]},
                           {radii[4], radii[5]},
                           {radii[6], radii[7]}};
    SkRRect rounded;
    rounded.setRectRadii(ToSkRect(rect), corners);
    surface->canvas->drawRRect(rounded, ToSkPaint(paint));
}

extern "C" void native_drawable_surface_draw_ring(NativeDrawableSurface* surface,
                                                  NativeDrawableRect rect, float inner_radius,
                                                  float thickness,
                                                  const NativeDrawablePaint* paint) {
    if (surface == nullptr || inner_radius < 0.0f || thickness <= 0.0f) return;
    const SkRect outer = ToSkRect(rect);
    const float center_x = outer.centerX();
    const float center_y = outer.centerY();
    const float outer_radius = inner_radius + thickness;
    SkPath path;
    path.setFillType(SkPathFillType::kEvenOdd);
    path.addOval(SkRect::MakeLTRB(center_x - outer_radius, center_y - outer_radius,
                                  center_x + outer_radius, center_y + outer_radius));
    path.addOval(SkRect::MakeLTRB(center_x - inner_radius, center_y - inner_radius,
                                  center_x + inner_radius, center_y + inner_radius));
    surface->canvas->drawPath(path, ToSkPaint(paint));
}

extern "C" void native_drawable_surface_apply_src_in_color(NativeDrawableSurface* surface,
                                                           uint32_t color) {
    if (surface != nullptr) surface->canvas->drawColor(color, SkBlendMode::kSrcIn);
}

extern "C" bool native_drawable_surface_draw_path(NativeDrawableSurface* surface,
                                                  const char* svg_path, float trim_start,
                                                  float trim_end, float trim_offset,
                                                  uint8_t fill_type,
                                                  const NativeDrawablePaint* paint,
                                                  char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr || svg_path == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid path draw arguments");
    }
    SkPath path;
    if (!SkParsePath::FromSVGString(svg_path, &path)) {
        return Fail(error_buffer, error_buffer_size, "invalid vector pathData");
    }
    return DrawVectorPath(surface, std::move(path), trim_start, trim_end, trim_offset, fill_type,
                          paint, error_buffer, error_buffer_size);
}

extern "C" bool native_drawable_surface_draw_morphed_path(
        NativeDrawableSurface* surface, const char* from_svg_path, const char* to_svg_path,
        float fraction, float trim_start, float trim_end, float trim_offset, uint8_t fill_type,
        const NativeDrawablePaint* paint, char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr || from_svg_path == nullptr || to_svg_path == nullptr ||
        !std::isfinite(fraction)) {
        return Fail(error_buffer, error_buffer_size, "invalid vector path morph arguments");
    }
    SkPath from;
    SkPath to;
    SkPath interpolated;
    const float clamped = std::clamp(fraction, 0.0f, 1.0f);
    if (!SkParsePath::FromSVGString(from_svg_path, &from) ||
        !SkParsePath::FromSVGString(to_svg_path, &to) || !from.isInterpolatable(to) ||
        !from.interpolate(to, 1.0f - clamped, &interpolated)) {
        return Fail(error_buffer, error_buffer_size, "incompatible animated-vector pathData");
    }
    return DrawVectorPath(surface, std::move(interpolated), trim_start, trim_end, trim_offset,
                          fill_type, paint, error_buffer, error_buffer_size);
}

extern "C" bool native_drawable_surface_draw_linear_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float start_x, float start_y,
        float end_x, float end_y, const uint32_t* colors, const float* positions,
        size_t color_count, uint8_t shape, const float* radii, float inner_radius, float thickness,
        const NativeDrawablePaint* paint, char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr ||
        !ValidateGradient(colors, positions, color_count, error_buffer, error_buffer_size)) {
        return false;
    }
    SkPaint native_paint = ToSkPaint(paint);
    const SkPoint points[] = {{start_x, start_y}, {end_x, end_y}};
    native_paint.setShader(SkGradientShader::MakeLinear(points, colors, positions,
                                                        static_cast<int>(color_count),
                                                        SkTileMode::kClamp));
    DrawGradientGeometry(surface->canvas.get(), rect, shape, radii, inner_radius, thickness,
                         native_paint);
    return true;
}

extern "C" bool native_drawable_surface_draw_radial_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float center_x, float center_y,
        float radius, const uint32_t* colors, const float* positions, size_t color_count,
        uint8_t shape, const float* radii, float inner_radius, float thickness,
        const NativeDrawablePaint* paint, char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr || !std::isfinite(radius) || radius <= 0.0f ||
        !ValidateGradient(colors, positions, color_count, error_buffer, error_buffer_size)) {
        return false;
    }
    SkPaint native_paint = ToSkPaint(paint);
    native_paint.setShader(SkGradientShader::MakeRadial({center_x, center_y}, radius, colors,
                                                        positions, static_cast<int>(color_count),
                                                        SkTileMode::kClamp));
    DrawGradientGeometry(surface->canvas.get(), rect, shape, radii, inner_radius, thickness,
                         native_paint);
    return true;
}

extern "C" bool native_drawable_surface_draw_sweep_gradient(
        NativeDrawableSurface* surface, NativeDrawableRect rect, float center_x, float center_y,
        const uint32_t* colors, const float* positions, size_t color_count, uint8_t shape,
        const float* radii, float inner_radius, float thickness, const NativeDrawablePaint* paint,
        char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr ||
        !ValidateGradient(colors, positions, color_count, error_buffer, error_buffer_size)) {
        return false;
    }
    SkPaint native_paint = ToSkPaint(paint);
    native_paint.setShader(SkGradientShader::MakeSweep(center_x, center_y, colors, positions,
                                                       static_cast<int>(color_count)));
    DrawGradientGeometry(surface->canvas.get(), rect, shape, radii, inner_radius, thickness,
                         native_paint);
    return true;
}

extern "C" NativeDrawableImage* native_drawable_image_decode(const uint8_t* bytes, size_t size,
                                                             NativeDrawableImageInfo* info,
                                                             char* error_buffer,
                                                             size_t error_buffer_size) {
    if (bytes == nullptr || size == 0 || info == nullptr) {
        return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                "invalid encoded image arguments");
    }
    auto data = SkData::MakeWithCopy(bytes, size);
    auto peeker = sk_make_sp<PatchPeeker>();
    auto codec = SkCodec::MakeFromData(data, peeker.get());
    if (codec == nullptr || !peeker->valid()) {
        return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                "Skia rejected encoded drawable image");
    }
    auto image = std::make_unique<NativeDrawableImage>();
    image->frame_count = std::max(1, codec->getFrameCount());
    image->repetition_count = codec->getRepetitionCount();
    image->frame_durations.reserve(image->frame_count);
    for (int32_t index = 0; index < image->frame_count; ++index) {
        SkCodec::FrameInfo frame_info;
        image->frame_durations.push_back(
                codec->getFrameInfo(index, &frame_info) ? std::max(1, frame_info.fDuration) : 16);
    }
    if (image->frame_count > 1) {
        auto android_codec = SkAndroidCodec::MakeFromData(std::move(data));
        if (android_codec == nullptr) {
            return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                    "failed to create animated image codec");
        }
        image->animated = SkAnimatedImage::Make(std::move(android_codec));
        if (image->animated == nullptr) {
            return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                    "failed to allocate animated image");
        }
    } else {
        SkImageInfo decode_info = codec->getInfo()
                                          .makeColorType(kN32_SkColorType)
                                          .makeAlphaType(kPremul_SkAlphaType)
                                          .makeColorSpace(SkColorSpace::MakeSRGB());
        if (!image->bitmap.tryAllocPixels(decode_info)) {
            return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                    "failed to allocate decoded image");
        }
        const SkCodec::Result result =
                codec->getPixels(decode_info, image->bitmap.getPixels(), image->bitmap.rowBytes());
        if (result != SkCodec::kSuccess && result != SkCodec::kIncompleteInput) {
            return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                    "failed to decode drawable image pixels");
        }
        image->bitmap.setImmutable();
    }
    image->nine_patch = peeker->patch();
    SkBitmap frame;
    const SkBitmap* current = CurrentBitmap(image.get(), &frame);
    if (current == nullptr || current->width() <= 0 || current->height() <= 0) {
        return FailPointer<NativeDrawableImage>(error_buffer, error_buffer_size,
                                                "decoded drawable has invalid dimensions");
    }
    info->width = current->width();
    info->height = current->height();
    info->frame_count = image->frame_count;
    info->repetition_count = image->repetition_count;
    info->nine_patch = !image->nine_patch.empty();
    return image.release();
}

extern "C" void native_drawable_image_destroy(NativeDrawableImage* image) {
    delete image;
}

extern "C" bool native_drawable_image_set_repetition_count(NativeDrawableImage* image,
                                                           int32_t count) {
    if (image == nullptr || image->animated == nullptr ||
        count < SkCodec::kRepetitionCountInfinite) {
        return false;
    }
    image->animated->setRepetitionCount(count);
    image->repetition_count = count;
    return true;
}

extern "C" int32_t native_drawable_image_advance(NativeDrawableImage* image) {
    return image == nullptr || image->animated == nullptr ? SkAnimatedImage::kFinished
                                                          : image->animated->decodeNextFrame();
}

extern "C" int32_t native_drawable_image_frame_duration(const NativeDrawableImage* image,
                                                        int32_t frame) {
    if (image == nullptr || frame < 0 ||
        static_cast<size_t>(frame) >= image->frame_durations.size()) {
        return -1;
    }
    return image->frame_durations[frame];
}

extern "C" bool native_drawable_surface_draw_image(NativeDrawableSurface* surface,
                                                   const NativeDrawableImage* image,
                                                   NativeDrawableRect destination, uint8_t alpha,
                                                   bool filter, bool mirror_x, int32_t tile_x,
                                                   int32_t tile_y, float tile_width,
                                                   float tile_height, char* error_buffer,
                                                   size_t error_buffer_size) {
    if (surface == nullptr || image == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid image draw arguments");
    }
    SkBitmap frame;
    const SkBitmap* bitmap = CurrentBitmap(image, &frame);
    if (bitmap == nullptr) {
        return Fail(error_buffer, error_buffer_size, "animated drawable has no current frame");
    }
    auto native_image = bitmap->asImage();
    if (native_image == nullptr) {
        return Fail(error_buffer, error_buffer_size, "decoded drawable has no SkImage");
    }
    SkPaint paint;
    paint.setAlpha(alpha);
    const SkRect destination_rect = ToSkRect(destination);
    const SkSamplingOptions sampling(filter ? SkFilterMode::kLinear : SkFilterMode::kNearest);
    const int save = surface->canvas->save();
    if (mirror_x) {
        surface->canvas->translate(destination_rect.left() + destination_rect.right(), 0.0f);
        surface->canvas->scale(-1.0f, 1.0f);
    }
    if (tile_x >= 0 || tile_y >= 0) {
        auto tile_mode = [](int32_t mode) {
            switch (mode) {
                case 1:
                    return SkTileMode::kRepeat;
                case 2:
                    return SkTileMode::kMirror;
                default:
                    return SkTileMode::kClamp;
            }
        };
        if (!std::isfinite(tile_width) || !std::isfinite(tile_height) || tile_width <= 0.0f ||
            tile_height <= 0.0f) {
            surface->canvas->restoreToCount(save);
            return Fail(error_buffer, error_buffer_size, "invalid bitmap tile dimensions");
        }
        SkMatrix local_matrix;
        local_matrix.setScale(tile_width / static_cast<float>(bitmap->width()),
                              tile_height / static_cast<float>(bitmap->height()));
        paint.setShader(native_image->makeShader(tile_mode(tile_x), tile_mode(tile_y), sampling,
                                                 &local_matrix));
        surface->canvas->drawRect(destination_rect, paint);
    } else {
        surface->canvas->drawImageRect(native_image, destination_rect, sampling, &paint);
    }
    surface->canvas->restoreToCount(save);
    return true;
}

extern "C" bool native_drawable_surface_draw_nine_patch(NativeDrawableSurface* surface,
                                                        const NativeDrawableImage* image,
                                                        NativeDrawableRect destination,
                                                        uint8_t alpha, bool filter,
                                                        char* error_buffer,
                                                        size_t error_buffer_size) {
    if (surface == nullptr || image == nullptr || image->nine_patch.empty()) {
        return Fail(error_buffer, error_buffer_size, "drawable image has no nine-patch chunk");
    }
    const auto* patch = reinterpret_cast<const Res_png_9patch*>(image->nine_patch.data());
    if (patch->numXDivs == 0 || patch->numYDivs == 0) {
        return Fail(error_buffer, error_buffer_size, "nine-patch chunk has no stretch divisions");
    }
    SkBitmap frame;
    const SkBitmap* bitmap = CurrentBitmap(image, &frame);
    auto native_image = bitmap == nullptr ? nullptr : bitmap->asImage();
    if (native_image == nullptr) {
        return Fail(error_buffer, error_buffer_size, "nine-patch image is unavailable");
    }
    SkCanvas::Lattice lattice{};
    lattice.fXDivs = patch->getXDivs();
    lattice.fYDivs = patch->getYDivs();
    lattice.fXCount = patch->numXDivs;
    lattice.fYCount = patch->numYDivs;
    if (lattice.fXCount > 0 && bitmap->width() == lattice.fXDivs[lattice.fXCount - 1]) {
        --lattice.fXCount;
    }
    if (lattice.fYCount > 0 && bitmap->height() == lattice.fYDivs[lattice.fYCount - 1]) {
        --lattice.fYCount;
    }
    SkPaint paint;
    paint.setAlpha(alpha);
    surface->canvas->drawImageLattice(native_image.get(), lattice, ToSkRect(destination),
                                      filter ? SkFilterMode::kLinear : SkFilterMode::kNearest,
                                      &paint);
    return true;
}

extern "C" bool native_drawable_surface_copy_argb8888(const NativeDrawableSurface* surface,
                                                      uint8_t* output, size_t output_size,
                                                      char* error_buffer,
                                                      size_t error_buffer_size) {
    if (surface == nullptr || output == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid drawable pixel output arguments");
    }
    const size_t required = surface->bitmap.computeByteSize();
    if (output_size != required) {
        return Fail(error_buffer, error_buffer_size, "drawable pixel output has wrong size");
    }
    std::memcpy(output, surface->bitmap.getPixels(), required);
    return true;
}

extern "C" bool native_drawable_surface_encode_png(const NativeDrawableSurface* surface,
                                                   const uint8_t** output, size_t* output_size,
                                                   char* error_buffer, size_t error_buffer_size) {
    if (surface == nullptr || output == nullptr || output_size == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid PNG output arguments");
    }
    SkDynamicMemoryWStream stream;
    SkPngEncoder::Options options;
    options.fZLibLevel = 9;
    if (!SkPngEncoder::Encode(&stream, surface->bitmap.pixmap(), options)) {
        return Fail(error_buffer, error_buffer_size, "Skia failed to encode drawable PNG");
    }
    sk_sp<SkData> data = stream.detachAsData();
    auto* bytes = static_cast<uint8_t*>(std::malloc(data->size()));
    if (bytes == nullptr && data->size() != 0) {
        return Fail(error_buffer, error_buffer_size, "failed to allocate encoded PNG result");
    }
    std::memcpy(bytes, data->data(), data->size());
    *output = bytes;
    *output_size = data->size();
    return true;
}

extern "C" void native_drawable_encoded_bytes_destroy(const uint8_t* bytes, size_t) {
    std::free(const_cast<uint8_t*>(bytes));
}
