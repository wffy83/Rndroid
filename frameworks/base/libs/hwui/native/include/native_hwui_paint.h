/* SPDX-License-Identifier: Apache-2.0 */
#pragma once

#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif
// ABI-INTEROP: PaintGlue::setAntiAlias
__attribute__((visibility("default"))) void native_hwui_paint_set_anti_alias(void* paint, bool enabled);
// ABI-INTEROP: PaintGlue::setFilterBitmap
__attribute__((visibility("default"))) void native_hwui_paint_set_filter_bitmap(void* paint, bool enabled);
// ABI-INTEROP: PaintGlue::setAlpha
__attribute__((visibility("default"))) void native_hwui_paint_set_alpha(void* paint, int32_t alpha);
// ABI-INTEROP: PaintGlue::setDither
__attribute__((visibility("default"))) void native_hwui_paint_set_dither(void* paint, bool dither);
// ABI-INTEROP: PaintGlue::initWithPaint
__attribute__((visibility("default"))) void* native_hwui_paint_copy(const void* paint);
// ABI-INTEROP: PaintGlue::getStringBounds
__attribute__((visibility("default")))
void native_hwui_paint_text_bounds(const void* paint, const uint16_t* text,
        int32_t count, int32_t bidi, int32_t* output);
// ABI-INTEROP: PaintGlue::equalsForTextMeasurement
__attribute__((visibility("default")))
bool native_hwui_paint_equals_for_text_measurement(const void* left, const void* right);
// ABI-INTEROP: SkMaskFilterGlue::destructor
__attribute__((visibility("default")))
void native_hwui_mask_filter_destroy(void* filter);
// ABI-INTEROP: PaintGlue::setMaskFilter
__attribute__((visibility("default")))
void native_hwui_paint_set_mask_filter(void* paint, void* filter);
// ABI-INTEROP: PaintGlue::setXfermode
__attribute__((visibility("default")))
void native_hwui_paint_set_xfermode(void* paint, int32_t mode);
// ABI-INTEROP: PaintGlue::getHinting
__attribute__((visibility("default")))
int32_t native_hwui_paint_get_hinting(const void* paint);
// ABI-INTEROP: PaintGlue::getStrokeWidth
__attribute__((visibility("default")))
float native_hwui_paint_get_stroke_width(const void* paint);
// ABI-INTEROP: PaintGlue::getStrokeMiter
__attribute__((visibility("default")))
float native_hwui_paint_get_stroke_miter(const void* paint);
// ABI-INTEROP: PaintGlue::getStrokeCap
__attribute__((visibility("default")))
int32_t native_hwui_paint_get_stroke_cap(const void* paint);
// ABI-INTEROP: PaintGlue::getStrokeJoin
__attribute__((visibility("default")))
int32_t native_hwui_paint_get_stroke_join(const void* paint);
// ABI-INTEROP: PaintGlue::getTextAlign
__attribute__((visibility("default")))
int32_t native_hwui_paint_get_text_align(const void* paint);
// ABI-INTEROP: PaintGlue::getTextSkewX
__attribute__((visibility("default")))
float native_hwui_paint_get_text_skew_x(const void* paint);
// ABI-INTEROP: original Paint hyphen-edit JNI operations.
__attribute__((visibility("default"))) void native_hwui_paint_set_hyphen_edits(void* paint, uint32_t start, uint32_t end);

// ABI-INTEROP: PaintGlue::getFlags
__attribute__((visibility("default"))) uint32_t native_hwui_paint_get_flags(const void* paint);
// ABI-INTEROP: PaintGlue::getFlags
__attribute__((visibility("default"))) void native_hwui_paint_set_flags(void* paint, uint32_t flags);
// ABI-INTEROP: PaintGlue::isElegantTextHeight
__attribute__((visibility("default"))) bool native_hwui_paint_get_elegant(const void* paint);
// ABI-INTEROP: PaintGlue::isElegantTextHeight
__attribute__((visibility("default"))) void native_hwui_paint_set_elegant(void* paint, bool elegant);
// ABI-INTEROP: PaintGlue::getLetterSpacing
__attribute__((visibility("default"))) float native_hwui_paint_get_letter_spacing(const void* paint);
// ABI-INTEROP: PaintGlue::getLetterSpacing
__attribute__((visibility("default"))) void native_hwui_paint_set_letter_spacing(void* paint, float spacing);
// ABI-INTEROP: PaintGlue::setFontFeatureSettings
__attribute__((visibility("default"))) void native_hwui_paint_set_font_features(
        void* paint, const uint8_t* settings, size_t length);
// ABI-INTEROP: PaintGlue::setShadowLayer
__attribute__((visibility("default"))) void native_hwui_paint_set_shadow(void* paint,
        float radius, float dx, float dy, const float* color, const void* color_space);
// ABI-INTEROP: PaintGlue::hasShadowLayer
__attribute__((visibility("default"))) bool native_hwui_paint_has_shadow_layer(const void* paint);
// ABI-INTEROP: PaintGlue::doTextAdvances
__attribute__((visibility("default"))) float native_hwui_paint_text_run_advances(
        const void* paint, const uint16_t* context, int32_t start, int32_t count,
        int32_t context_count, bool rtl, float* advances);
// ABI-INTEROP: PaintGlue::ascent
__attribute__((visibility("default"))) float native_hwui_paint_ascent(void* paint);
// ABI-INTEROP: PaintGlue::getStyle
__attribute__((visibility("default"))) int32_t native_hwui_paint_get_style(const void* paint);
// ABI-INTEROP: PaintGlue::getTextScaleX
__attribute__((visibility("default"))) float native_hwui_paint_get_text_scale_x(const void* paint);

// Internal owner boundary. Handles exclusively own android::Paint; callers
// serialize access and destroy each handle exactly once. Tags are NUL-terminated.
__attribute__((visibility("default"))) void* native_hwui_paint_create(uint32_t flags);
__attribute__((visibility("default"))) void native_hwui_paint_destroy(void* paint);
__attribute__((visibility("default"))) void native_hwui_paint_set_color(void* paint, uint32_t color);
__attribute__((visibility("default"))) void native_hwui_paint_set_style(void* paint, int32_t style);
__attribute__((visibility("default"))) void native_hwui_paint_set_stroke_width(void* paint, float width);
__attribute__((visibility("default"))) void native_hwui_paint_set_stroke_join(void* paint, int join);
__attribute__((visibility("default"))) void native_hwui_paint_set_stroke_miter(void* paint, float miter);
// Retains the nullable effect through SkPaint's original reference counting.
__attribute__((visibility("default"))) void native_hwui_paint_set_path_effect(void* paint, void* effect);
// Original nSetColorFilter retains the nullable filter in this same native Paint.
__attribute__((visibility("default"))) void native_hwui_paint_set_color_filter(void* paint, void* filter);
// ABI-INTEROP: PaintGlue::setShader
__attribute__((visibility("default"))) void native_hwui_paint_set_shader(void* paint, void* shader);
// ABI-INTEROP: PaintGlue::getFlags
__attribute__((visibility("default"))) bool native_hwui_paint_is_filter_bitmap(const void* paint);
__attribute__((visibility("default"))) uint32_t native_hwui_paint_register_locales(
        void* paint, const char* tags);
__attribute__((visibility("default"))) void native_hwui_paint_set_locale_id(
        void* paint, uint32_t locale_id);
// API: M:android.graphics.Paint#getTextSize()
__attribute__((visibility("default"))) float native_hwui_paint_get_text_size(const void* paint);
// API: M:android.graphics.Paint#setTextSize(float)
__attribute__((visibility("default"))) void native_hwui_paint_set_text_size(void* paint, float size);
// API: M:android.graphics.Paint#setFakeBoldText(boolean)
__attribute__((visibility("default"))) void native_hwui_paint_set_fake_bold_text(void* paint, bool bold);
// API: M:android.graphics.Paint#setTextSkewX(float)
__attribute__((visibility("default"))) void native_hwui_paint_set_text_skew_x(void* paint, float skew);
// API: M:android.graphics.Paint#setTextScaleX(float)
__attribute__((visibility("default"))) void native_hwui_paint_set_text_scale_x(void* paint, float scale);
// API: M:android.graphics.Paint#setTypeface(android.graphics.Typeface)
__attribute__((visibility("default"))) void native_hwui_paint_set_typeface(void* paint, const void* typeface);
// ABI-INTEROP: PaintGlue.assign/getMetricsInternal/doFontExtent/doRunAdvance.
__attribute__((visibility("default"))) void native_hwui_paint_assign(void* destination, const void* source);
__attribute__((visibility("default"))) void native_hwui_paint_font_metrics_float(void* paint,
        float* output);
__attribute__((visibility("default"))) void native_hwui_paint_font_metrics(void* paint,
        const uint16_t* text, size_t length, bool fallback, int32_t* output);
__attribute__((visibility("default"))) float native_hwui_paint_full_run_advance(
        const void* paint, const uint16_t* text, size_t length);
// ABI-INTEROP: PaintGlue::doRunAdvance
__attribute__((visibility("default"))) float native_hwui_paint_run_character_advance(
        const void* paint, const uint16_t* context, int32_t start, int32_t count,
        int32_t context_count, bool rtl, int32_t offset, float* scratch, bool distribute);
// ABI-INTEROP: PaintGlue::doOffsetForAdvance
__attribute__((visibility("default"))) int32_t native_hwui_paint_offset_for_advance(
        const void* paint, const uint16_t* context, int32_t start, int32_t count,
        int32_t context_count, bool rtl, float advance, float* scratch);
// ABI-INTEROP: PaintGlue::doTextRunCursor
__attribute__((visibility("default"))) int32_t native_hwui_paint_text_run_cursor(
        const void* paint, const uint16_t* text, int32_t start, int32_t count,
        bool rtl, int32_t offset, int32_t option, float* scratch);
// ABI-INTEROP: PaintGlue::doFontExtent
__attribute__((visibility("default"))) void native_hwui_paint_font_metrics_run(
        void* paint, const uint16_t* context, int32_t start, int32_t count,
        int32_t context_count, bool rtl, int32_t* output);
// ABI-INTEROP: PaintGlue::doTextAdvances
__attribute__((visibility("default"))) float native_hwui_paint_text_advances_bidi(
        const void* paint, const uint16_t* text, int32_t start, int32_t count,
        int32_t context_count, int32_t bidi, float* advances);
// ABI-INTEROP: PaintGlue::getWordSpacing
__attribute__((visibility("default"))) float native_hwui_paint_get_word_spacing(const void* paint);
// ABI-INTEROP: PaintGlue::setWordSpacing
__attribute__((visibility("default"))) void native_hwui_paint_set_word_spacing(void* paint, float value);
// ABI-INTEROP: PaintGlue::getStartHyphenEdit
__attribute__((visibility("default"))) uint32_t native_hwui_paint_get_start_hyphen_edit(const void* paint);
// ABI-INTEROP: PaintGlue::getEndHyphenEdit
__attribute__((visibility("default"))) uint32_t native_hwui_paint_get_end_hyphen_edit(const void* paint);
// ABI-INTEROP: PaintGlue::getUnderlinePosition
__attribute__((visibility("default"))) float native_hwui_paint_get_underline_position(void* paint);
// ABI-INTEROP: PaintGlue::getUnderlineThickness
__attribute__((visibility("default"))) float native_hwui_paint_get_underline_thickness(void* paint);
// ABI-INTEROP: PaintGlue::getStrikeThruPosition
__attribute__((visibility("default"))) float native_hwui_paint_get_strike_through_position(const void* paint);
// ABI-INTEROP: PaintGlue::getStrikeThruThickness
__attribute__((visibility("default"))) float native_hwui_paint_get_strike_through_thickness(const void* paint);

#ifdef __cplusplus
}
#endif
