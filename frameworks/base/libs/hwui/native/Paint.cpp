/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_paint.h"

#include "hwui/Paint.h"
#include "hwui/Typeface.h"
#include "hwui/MinikinUtils.h"
#include "hwui/MinikinSkia.h"
#include "SkFontMetrics.h"
#include "SkPathEffect.h"
#include "SkColorFilter.h"
#include "SkShader.h"
#include "SkMaskFilter.h"
#include "hwui/BlurDrawLooper.h"
#include "utils/Blur.h"
#include "SkColorSpace.h"
#include <minikin/LocaleList.h>
#include <minikin/GraphemeBreak.h>
#include <minikin/Measurement.h>
#include <minikin/MinikinPaint.h>
#include <cstddef>
#include <cstdint>
#include <algorithm>
// ABI-INTEROP: PaintGlue::setAntiAlias
extern "C" void native_hwui_paint_set_anti_alias(void* value, bool enabled) {
    static_cast<android::Paint*>(value)->setAntiAlias(enabled);
}
// ABI-INTEROP: PaintGlue::setFilterBitmap
extern "C" void native_hwui_paint_set_filter_bitmap(void* value, bool enabled) {
    static_cast<android::Paint*>(value)->setFilterBitmap(enabled);
}
#include <new>

// ABI-INTEROP: PaintGlue::getStringBounds
extern "C" void native_hwui_paint_text_bounds(const void* value, const uint16_t* text,
        int32_t count, int32_t bidi, int32_t* output) {
    const auto* paint = static_cast<const android::Paint*>(value);
    const auto* typeface = paint->getAndroidTypeface();
    minikin::MinikinRect bounds;
    android::MinikinUtils::getBounds(paint, static_cast<minikin::Bidi>(bidi),
            typeface, text, count, &bounds);
    const SkRect rect = SkRect::MakeLTRB(bounds.mLeft, bounds.mTop, bounds.mRight, bounds.mBottom);
    SkIRect rounded;
    rect.roundOut(&rounded);
    output[0] = rounded.left();
    output[1] = rounded.top();
    output[2] = rounded.right();
    output[3] = rounded.bottom();
}

// ABI-INTEROP: PaintGlue::equalsForTextMeasurement
extern "C" bool native_hwui_paint_equals_for_text_measurement(const void* leftValue, const void* rightValue) {
    if (leftValue == rightValue) return true;
    const auto* left = static_cast<const android::Paint*>(leftValue);
    const auto* right = static_cast<const android::Paint*>(rightValue);
    const auto* leftTypeface = android::Typeface::resolveDefault(left->getAndroidTypeface());
    const auto* rightTypeface = android::Typeface::resolveDefault(right->getAndroidTypeface());
    const minikin::MinikinPaint leftMinikin = android::MinikinUtils::prepareMinikinPaint(left, leftTypeface);
    const minikin::MinikinPaint rightMinikin = android::MinikinUtils::prepareMinikinPaint(right, rightTypeface);
    return leftMinikin == rightMinikin;
}

// ABI-INTEROP: SkMaskFilterGlue::destructor
extern "C" void native_hwui_mask_filter_destroy(void* filter) {
    SkSafeUnref(static_cast<SkMaskFilter*>(filter));
}
// ABI-INTEROP: PaintGlue::setMaskFilter
extern "C" void native_hwui_paint_set_mask_filter(void* value, void* filter) {
    static_cast<android::Paint*>(value)->setMaskFilter(sk_ref_sp(static_cast<SkMaskFilter*>(filter)));
}
// ABI-INTEROP: PaintGlue::setXfermode
extern "C" void native_hwui_paint_set_xfermode(void* value, int32_t mode) {
    static_cast<android::Paint*>(value)->setBlendMode(static_cast<SkBlendMode>(mode));
}
// ABI-INTEROP: PaintGlue::getHinting
extern "C" int32_t native_hwui_paint_get_hinting(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return paint->getSkFont().getHinting() == SkFontHinting::kNone ? 0 : 1;
}
// ABI-INTEROP: PaintGlue::getStrokeWidth
extern "C" float native_hwui_paint_get_stroke_width(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return SkScalarToFloat(paint->getStrokeWidth());
}
// ABI-INTEROP: PaintGlue::getStrokeMiter
extern "C" float native_hwui_paint_get_stroke_miter(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return SkScalarToFloat(paint->getStrokeMiter());
}
// ABI-INTEROP: PaintGlue::getStrokeCap
extern "C" int32_t native_hwui_paint_get_stroke_cap(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return static_cast<int32_t>(paint->getStrokeCap());
}
// ABI-INTEROP: PaintGlue::getStrokeJoin
extern "C" int32_t native_hwui_paint_get_stroke_join(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return static_cast<int32_t>(paint->getStrokeJoin());
}
// ABI-INTEROP: PaintGlue::getTextAlign
extern "C" int32_t native_hwui_paint_get_text_align(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return static_cast<int32_t>(paint->getTextAlign());
}
// ABI-INTEROP: PaintGlue::getTextSkewX
extern "C" float native_hwui_paint_get_text_skew_x(const void* value) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return SkScalarToFloat(paint->getSkFont().getSkewX());
}

// ABI-INTEROP: PaintGlue::getFlags
uint32_t native_hwui_paint_get_flags(const void* value) {
    return static_cast<const android::Paint*>(value)->getJavaFlags();
}
// ABI-INTEROP: PaintGlue::getFlags
void native_hwui_paint_set_flags(void* value, uint32_t flags) {
    static_cast<android::Paint*>(value)->setJavaFlags(flags);
}
// ABI-INTEROP: PaintGlue::isElegantTextHeight
bool native_hwui_paint_get_elegant(const void* value) {
    return static_cast<const android::Paint*>(value)->getFamilyVariant()
            == minikin::FamilyVariant::ELEGANT;
}
// ABI-INTEROP: PaintGlue::isElegantTextHeight
void native_hwui_paint_set_elegant(void* value, bool elegant) {
    static_cast<android::Paint*>(value)->setFamilyVariant(elegant
            ? minikin::FamilyVariant::ELEGANT : minikin::FamilyVariant::DEFAULT);
}
// ABI-INTEROP: PaintGlue::getLetterSpacing
float native_hwui_paint_get_letter_spacing(const void* value) {
    return static_cast<const android::Paint*>(value)->getLetterSpacing();
}
// ABI-INTEROP: PaintGlue::getLetterSpacing
void native_hwui_paint_set_letter_spacing(void* value, float spacing) {
    static_cast<android::Paint*>(value)->setLetterSpacing(spacing);
}
// ABI-INTEROP: PaintGlue::setFontFeatureSettings
void native_hwui_paint_set_font_features(void* value, const uint8_t* settings, size_t length) {
    static_cast<android::Paint*>(value)->setFontFeatureSettings(length == 0 ? std::string()
            : std::string(reinterpret_cast<const char*>(settings), length));
}
// ABI-INTEROP: PaintGlue::setShadowLayer
void native_hwui_paint_set_shadow(void* value, float radius, float dx, float dy,
        const float* components, const void* colorSpace) {
    auto* paint = static_cast<android::Paint*>(value);
    if (radius <= 0) {
        paint->setLooper(nullptr);
    } else {
        const SkColor4f color = {components[0], components[1], components[2], components[3]};
        auto* space = const_cast<SkColorSpace*>(static_cast<const SkColorSpace*>(colorSpace));
        const float sigma = android::uirenderer::Blur::convertRadiusToSigma(radius);
        paint->setLooper(android::BlurDrawLooper::Make(color, space, sigma, {dx, dy}));
    }
}
// ABI-INTEROP: PaintGlue::hasShadowLayer
extern "C" bool native_hwui_paint_has_shadow_layer(const void* value) {
    return static_cast<const android::Paint*>(value)->getLooper() != nullptr;
}
// ABI-INTEROP: PaintGlue::doTextAdvances
// and performs SetFloatArrayRegion only after the native measurement returns.
float native_hwui_paint_text_run_advances(const void* value, const uint16_t* context,
        int32_t start, int32_t count, int32_t contextCount, bool rtl, float* advances) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return android::MinikinUtils::measureText(paint,
            rtl ? minikin::Bidi::FORCE_RTL : minikin::Bidi::FORCE_LTR,
            paint->getAndroidTypeface(), context, start, count, contextCount, advances);
}

// ABI-INTEROP: original PaintGlue.assign. Skia remains the allocation/effect owner.
void native_hwui_paint_assign(void* destination, const void* source) {
    *static_cast<android::Paint*>(destination) = *static_cast<const android::Paint*>(source);
}
// ABI-INTEROP: original PaintGlue setStartHyphenEdit, then setEndHyphenEdit.
void native_hwui_paint_set_hyphen_edits(void* value, uint32_t start, uint32_t end) {
    auto* paint = static_cast<android::Paint*>(value);
    paint->setStartHyphenEdit(start);
    paint->setEndHyphenEdit(end);
}

// Original PaintGlue.getMetricsInternal, without Java FontMetrics field stores.
// The same Typeface base font, fakery save/restore and ELEGANT constants apply.
static void nativePaintMetrics(android::Paint* paint, SkFontMetrics* metrics) {
    SkFont* font = &paint->getSkFont();
    const android::Typeface* typeface = android::Typeface::resolveDefault(paint->getAndroidTypeface());
    minikin::FakedFont baseFont = typeface->fFontCollection->baseFontFaked(typeface->fStyle);
    const float skew = font->getSkewX();
    const bool bold = font->isEmbolden();
    android::MinikinFontSkia::populateSkFont(font, baseFont.font->typeface().get(), baseFont.fakery);
    font->getMetrics(metrics);
    font->setSkewX(skew);
    font->setEmbolden(bold);
    if (paint->getFamilyVariant() == minikin::FamilyVariant::ELEGANT) {
        const SkScalar size = font->getSize();
        metrics->fTop = -size * 2500 / 2048;
        metrics->fBottom = -size * -1000 / 2048;
        metrics->fAscent = -size * 1900 / 2048;
        metrics->fDescent = -size * -500 / 2048;
        metrics->fLeading = size * 0 / 2048;
    }
}

// ABI-INTEROP: PaintGlue::getFontMetrics / GraphicsJNI::set_metrics.
// Preserve the original unrounded float fields; getFontMetricsInt is distinct.
void native_hwui_paint_font_metrics_float(void* value, float* output) {
    SkFontMetrics metrics;
    nativePaintMetrics(static_cast<android::Paint*>(value), &metrics);
    output[0] = SkScalarToFloat(metrics.fTop);
    output[1] = SkScalarToFloat(metrics.fAscent);
    output[2] = SkScalarToFloat(metrics.fDescent);
    output[3] = SkScalarToFloat(metrics.fBottom);
    output[4] = SkScalarToFloat(metrics.fLeading);
}

// ABI-INTEROP: PaintGlue::ascent
float native_hwui_paint_ascent(void* value) {
    SkFontMetrics metrics;
    nativePaintMetrics(static_cast<android::Paint*>(value), &metrics);
    return SkScalarToFloat(metrics.fAscent);
}
// ABI-INTEROP: PaintGlue::getStyle
int32_t native_hwui_paint_get_style(const void* value) {
    return static_cast<int32_t>(static_cast<const android::Paint*>(value)->getStyle());
}
// ABI-INTEROP: PaintGlue::getTextScaleX
float native_hwui_paint_get_text_scale_x(const void* value) {
    return SkScalarToFloat(static_cast<const android::Paint*>(value)->getSkFont().getScaleX());
}

// ABI-INTEROP: getFontMetricsInt / doFontExtent, including original GraphicsJNI rounding.
void native_hwui_paint_font_metrics(void* value, const uint16_t* text, size_t length,
        bool fallback, int32_t* output) {
    auto* paint = static_cast<android::Paint*>(value);
    minikin::MinikinExtent extent;
    if (fallback) {
        extent = android::MinikinUtils::getFontExtent(paint, minikin::Bidi::FORCE_LTR,
                paint->getAndroidTypeface(), text, 0, length, length);
    }
    SkFontMetrics metrics;
    nativePaintMetrics(paint, &metrics);
    if (fallback) {
        metrics.fAscent = extent.ascent;
        metrics.fDescent = extent.descent;
        metrics.fTop = std::min(metrics.fAscent, metrics.fTop);
        metrics.fBottom = std::max(metrics.fDescent, metrics.fBottom);
    }
    output[0] = SkScalarFloorToInt(metrics.fTop);
    output[1] = SkScalarRoundToInt(metrics.fAscent);
    output[2] = SkScalarRoundToInt(metrics.fDescent);
    output[3] = SkScalarCeilToInt(metrics.fBottom);
    output[4] = SkScalarRoundToInt(metrics.fLeading);
}

// ABI-INTEROP: PaintGlue.doRunAdvance's offset==start+count && !advances branch.
float native_hwui_paint_full_run_advance(const void* value, const uint16_t* text, size_t length) {
    auto* paint = static_cast<const android::Paint*>(value);
    return android::MinikinUtils::measureText(paint, minikin::Bidi::FORCE_LTR,
            paint->getAndroidTypeface(), text, 0, length, length, nullptr);
}

// ABI-INTEROP: PaintGlue::doRunAdvance. The caller supplies original temporary
// advances storage; no JNI array or another Minikin engine is introduced.
float native_hwui_paint_run_character_advance(const void* value, const uint16_t* text,
        int32_t start, int32_t count, int32_t contextCount, bool rtl, int32_t offset,
        float* advances, bool distribute) {
    const auto* paint = static_cast<const android::Paint*>(value);
    const auto bidi = rtl ? minikin::Bidi::FORCE_RTL : minikin::Bidi::FORCE_LTR;
    if (offset == start + count && !distribute) {
        return android::MinikinUtils::measureText(paint, bidi, paint->getAndroidTypeface(),
                text, start, count, contextCount, nullptr);
    }
    android::MinikinUtils::measureText(paint, bidi, paint->getAndroidTypeface(),
            text, start, count, contextCount, advances);
    const float result = minikin::getRunAdvance(advances, text, start, count, offset);
    if (distribute) minikin::distributeAdvances(advances, text, start, count);
    return result;
}
// ABI-INTEROP: PaintGlue::doOffsetForAdvance
int32_t native_hwui_paint_offset_for_advance(const void* value, const uint16_t* text,
        int32_t start, int32_t count, int32_t contextCount, bool rtl, float advance,
        float* advances) {
    const auto* paint = static_cast<const android::Paint*>(value);
    const auto bidi = rtl ? minikin::Bidi::FORCE_RTL : minikin::Bidi::FORCE_LTR;
    android::MinikinUtils::measureText(paint, bidi, paint->getAndroidTypeface(),
            text, start, count, contextCount, advances);
    return minikin::getOffsetForAdvance(advances, text, start, count, advance);
}
// ABI-INTEROP: PaintGlue::doTextRunCursor
int32_t native_hwui_paint_text_run_cursor(const void* value, const uint16_t* text,
        int32_t start, int32_t count, bool rtl, int32_t offset, int32_t option, float* advances) {
    const auto* paint = static_cast<const android::Paint*>(value);
    const auto bidi = rtl ? minikin::Bidi::FORCE_RTL : minikin::Bidi::FORCE_LTR;
    android::MinikinUtils::measureText(paint, bidi, paint->getAndroidTypeface(),
            text, start, count, start + count, advances);
    return static_cast<int32_t>(minikin::GraphemeBreak::getTextRunCursor(advances, text,
            start, count, offset, static_cast<minikin::GraphemeBreak::MoveOpt>(option)));
}
// ABI-INTEROP: PaintGlue::doFontExtent, same fallback extent and rounding.
void native_hwui_paint_font_metrics_run(void* value, const uint16_t* text,
        int32_t start, int32_t count, int32_t contextCount, bool rtl, int32_t* output) {
    auto* paint = static_cast<android::Paint*>(value);
    const auto bidi = rtl ? minikin::Bidi::FORCE_RTL : minikin::Bidi::FORCE_LTR;
    const auto extent = android::MinikinUtils::getFontExtent(paint, bidi,
            paint->getAndroidTypeface(), text, start, count, contextCount);
    SkFontMetrics metrics;
    nativePaintMetrics(paint, &metrics);
    metrics.fAscent = extent.ascent;
    metrics.fDescent = extent.descent;
    metrics.fTop = std::min(metrics.fAscent, metrics.fTop);
    metrics.fBottom = std::max(metrics.fDescent, metrics.fBottom);
    output[0] = SkScalarFloorToInt(metrics.fTop);
    output[1] = SkScalarRoundToInt(metrics.fAscent);
    output[2] = SkScalarRoundToInt(metrics.fDescent);
    output[3] = SkScalarCeilToInt(metrics.fBottom);
    output[4] = SkScalarRoundToInt(metrics.fLeading);
}
// ABI-INTEROP: PaintGlue::doTextAdvances
float native_hwui_paint_text_advances_bidi(const void* value, const uint16_t* text,
        int32_t start, int32_t count, int32_t contextCount, int32_t bidi, float* advances) {
    const auto* paint = static_cast<const android::Paint*>(value);
    return android::MinikinUtils::measureText(paint, static_cast<minikin::Bidi>(bidi),
            paint->getAndroidTypeface(), text, start, count, contextCount, advances);
}
// ABI-INTEROP: PaintGlue::getWordSpacing
float native_hwui_paint_get_word_spacing(const void* value) {
    return static_cast<const android::Paint*>(value)->getWordSpacing();
}
// ABI-INTEROP: PaintGlue::setWordSpacing
void native_hwui_paint_set_word_spacing(void* value, float spacing) {
    static_cast<android::Paint*>(value)->setWordSpacing(spacing);
}
// ABI-INTEROP: PaintGlue::getStartHyphenEdit
uint32_t native_hwui_paint_get_start_hyphen_edit(const void* value) {
    return static_cast<uint32_t>(static_cast<const android::Paint*>(value)->getStartHyphenEdit());
}
// ABI-INTEROP: PaintGlue::getEndHyphenEdit
uint32_t native_hwui_paint_get_end_hyphen_edit(const void* value) {
    return static_cast<uint32_t>(static_cast<const android::Paint*>(value)->getEndHyphenEdit());
}
// ABI-INTEROP: PaintGlue::getUnderlinePosition
float native_hwui_paint_get_underline_position(void* value) {
    SkFontMetrics metrics;
    nativePaintMetrics(static_cast<android::Paint*>(value), &metrics);
    SkScalar position;
    return metrics.hasUnderlinePosition(&position) ? SkScalarToFloat(position)
            : android::Paint::kStdUnderline_Top * static_cast<android::Paint*>(value)->getSkFont().getSize();
}
// ABI-INTEROP: PaintGlue::getUnderlineThickness
float native_hwui_paint_get_underline_thickness(void* value) {
    SkFontMetrics metrics;
    nativePaintMetrics(static_cast<android::Paint*>(value), &metrics);
    SkScalar thickness;
    return metrics.hasUnderlineThickness(&thickness) ? SkScalarToFloat(thickness)
            : android::Paint::kStdUnderline_Thickness * static_cast<android::Paint*>(value)->getSkFont().getSize();
}
// ABI-INTEROP: PaintGlue::getStrikeThruPosition
float native_hwui_paint_get_strike_through_position(const void* value) {
    return android::Paint::kStdStrikeThru_Top * static_cast<const android::Paint*>(value)->getSkFont().getSize();
}
// ABI-INTEROP: PaintGlue::getStrikeThruThickness
float native_hwui_paint_get_strike_through_thickness(const void* value) {
    return android::Paint::kStdStrikeThru_Thickness * static_cast<const android::Paint*>(value)->getSkFont().getSize();
}

void* native_hwui_paint_create(uint32_t flags) {
    auto* paint = new android::Paint();
    paint->setJavaFlags(flags);
    return paint;
}

void native_hwui_paint_destroy(void* paint) {
    delete static_cast<android::Paint*>(paint);
}

void native_hwui_paint_set_color(void* paint, uint32_t color) {
    static_cast<android::Paint*>(paint)->setColor(color);
}

// ABI-INTEROP: PaintGlue::setAlpha
void native_hwui_paint_set_alpha(void* paint, int32_t alpha) {
    static_cast<android::Paint*>(paint)->setAlpha(alpha);
}

// ABI-INTEROP: PaintGlue::setDither
void native_hwui_paint_set_dither(void* paint, bool dither) {
    static_cast<android::Paint*>(paint)->setDither(dither);
}

// ABI-INTEROP: PaintGlue::initWithPaint
void* native_hwui_paint_copy(const void* paint) {
    return new (std::nothrow) android::Paint(*static_cast<const android::Paint*>(paint));
}

void native_hwui_paint_set_style(void* paint, int32_t style) {
    static_cast<android::Paint*>(paint)->setStyle(static_cast<SkPaint::Style>(style));
}

void native_hwui_paint_set_stroke_width(void* paint, float width) {
    static_cast<android::Paint*>(paint)->setStrokeWidth(width);
}

// ABI-INTEROP: PaintGlue::setStrokeJoin
extern "C" void native_hwui_paint_set_stroke_join(void* paint, int join) {
    static_cast<android::Paint*>(paint)->setStrokeJoin(static_cast<SkPaint::Join>(join));
}

// ABI-INTEROP: PaintGlue::setStrokeMiter
extern "C" void native_hwui_paint_set_stroke_miter(void* paint, float miter) {
    static_cast<android::Paint*>(paint)->setStrokeMiter(miter);
}

void native_hwui_paint_set_path_effect(void* paint, void* effect) {
    static_cast<android::Paint*>(paint)->setPathEffect(sk_ref_sp(static_cast<SkPathEffect*>(effect)));
}

void native_hwui_paint_set_color_filter(void* paint, void* filter) {
    static_cast<android::Paint*>(paint)->setColorFilter(sk_ref_sp(static_cast<SkColorFilter*>(filter)));
}

// ABI-INTEROP: PaintGlue::setShader
void native_hwui_paint_set_shader(void* paint, void* shader) {
    static_cast<android::Paint*>(paint)->setShader(sk_ref_sp(static_cast<SkShader*>(shader)));
}
// ABI-INTEROP: PaintGlue::getFlags
bool native_hwui_paint_is_filter_bitmap(const void* paint) {
    return static_cast<const android::Paint*>(paint)->isFilterBitmap();
}

uint32_t native_hwui_paint_register_locales(void* paint, const char* tags) {
    const uint32_t id = minikin::registerLocaleList(tags);
    static_cast<android::Paint*>(paint)->setMinikinLocaleListId(id);
    return id;
}

void native_hwui_paint_set_locale_id(void* paint, uint32_t locale_id) {
    static_cast<android::Paint*>(paint)->setMinikinLocaleListId(locale_id);
}

// API: M:android.graphics.Paint#setTypeface(android.graphics.Typeface)
extern "C" void native_hwui_paint_set_typeface(void* paint, const void* typeface) {
    static_cast<android::Paint*>(paint)->setAndroidTypeface(
            const_cast<android::Typeface*>(static_cast<const android::Typeface*>(typeface)));
}

// API: M:android.graphics.Paint#getTextSize()
extern "C" float native_hwui_paint_get_text_size(const void* paint) {
    return SkScalarToFloat(static_cast<const android::Paint*>(paint)->getSkFont().getSize());
}

// Original PaintGlue.setTextSize, including the native nonnegative guard.
// API: M:android.graphics.Paint#setTextSize(float)
extern "C" void native_hwui_paint_set_text_size(void* paint, float size) {
    if (size >= 0) {
        static_cast<android::Paint*>(paint)->getSkFont().setSize(size);
    }
}

// API: M:android.graphics.Paint#setFakeBoldText(boolean)
extern "C" void native_hwui_paint_set_fake_bold_text(void* paint, bool bold) {
    static_cast<android::Paint*>(paint)->getSkFont().setEmbolden(bold);
}

// API: M:android.graphics.Paint#setTextSkewX(float)
extern "C" void native_hwui_paint_set_text_skew_x(void* paint, float skew) {
    static_cast<android::Paint*>(paint)->getSkFont().setSkewX(skew);
}

// API: M:android.graphics.Paint#setTextScaleX(float)
extern "C" void native_hwui_paint_set_text_scale_x(void* paint, float scale) {
    static_cast<android::Paint*>(paint)->getSkFont().setScaleX(scale);
}

// TextUtils.makeSafeForPresentation's TextPaint() at size 42. Only its proven
// plain-Latin fast path consumes this measurement; complex shaping/ellipsis is
// not silently approximated by the client.
extern "C" __attribute__((visibility("default"))) bool native_hwui_text_paint_measure_safe_label(
        const uint16_t* text, size_t length, float* width) {
    if (width == nullptr || (text == nullptr && length != 0)) return false;
    if (length == 0) {
        *width = 0.0f;
        return true;
    }
    android::Paint paint;
    // Paint() applies ANTI_ALIAS_FLAG | HIDDEN_DEFAULT_PAINT_FLAGS: 0x1, 0x2,
    // DEV_KERN_TEXT_FLAG 0x100 and EMBEDDED_BITMAP_TEXT_FLAG 0x400.
    paint.setJavaFlags(0x503);
    paint.getSkFont().setSize(42.0f);
    *width = android::MinikinUtils::measureText(&paint, minikin::Bidi::LTR, nullptr,
            text, 0, length, length, nullptr);
    return true;
}

