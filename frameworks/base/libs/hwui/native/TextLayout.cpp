/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_text_layout.h"
#include <hwui/MinikinUtils.h>
#include <hwui/Paint.h>
#include <hwui/Typeface.h>
#include <minikin/AndroidLineBreakerHelper.h>
#include <minikin/MeasuredText.h>
#include <unicode/ubidi.h>
#include "SkRect.h"
#include <memory>
#include <utility>
#include <vector>

static_assert(offsetof(NativeLineBreakParams, first_width) == 0);
static_assert(offsetof(NativeLineBreakParams, first_line_count) == 4);
static_assert(offsetof(NativeLineBreakParams, rest_width) == 8);
#if INTPTR_MAX == INT64_MAX
static_assert(sizeof(NativeLineBreakParams) == 40);
static_assert(offsetof(NativeLineBreakParams, tab_stops) == 16);
static_assert(offsetof(NativeLineBreakParams, tab_count) == 24);
static_assert(offsetof(NativeLineBreakParams, default_tab_stop) == 32);
static_assert(offsetof(NativeLineBreakParams, indents_offset) == 36);
#else
static_assert(sizeof(NativeLineBreakParams) == 28);
static_assert(offsetof(NativeLineBreakParams, tab_stops) == 12);
static_assert(offsetof(NativeLineBreakParams, tab_count) == 16);
static_assert(offsetof(NativeLineBreakParams, default_tab_stop) == 20);
static_assert(offsetof(NativeLineBreakParams, indents_offset) == 24);
#endif

// ABI-INTEROP: nInitBuilder
extern "C" void* native_hwui_measured_text_builder_create() {
    return new minikin::MeasuredTextBuilder();
}
// ABI-INTEROP: nAddStyleRun
extern "C" void native_hwui_measured_text_builder_add_style(void* builder, void* rawPaint,
        int32_t lineBreakStyle, int32_t lineBreakWordStyle, int32_t start, int32_t end, bool rtl) {
    auto* paint = static_cast<android::Paint*>(rawPaint);
    const auto* typeface = android::Typeface::resolveDefault(paint->getAndroidTypeface());
    auto minikinPaint = android::MinikinUtils::prepareMinikinPaint(paint, typeface);
    static_cast<minikin::MeasuredTextBuilder*>(builder)->addStyleRun(
            start, end, std::move(minikinPaint), lineBreakStyle, lineBreakWordStyle, rtl);
}
// ABI-INTEROP: nAddReplacementRun
extern "C" void native_hwui_measured_text_builder_add_replacement(void* builder, void* rawPaint,
        int32_t start, int32_t end, float width) {
    static_cast<minikin::MeasuredTextBuilder*>(builder)->addReplacementRun(
            start, end, width, static_cast<android::Paint*>(rawPaint)->getMinikinLocaleListId());
}
// ABI-INTEROP: nBuildMeasuredText
extern "C" void* native_hwui_measured_text_builder_build(void* builder, void* hint,
        const uint16_t* text, size_t length, bool hyphenation, bool layout, bool fastHyphenation) {
    const minikin::U16StringPiece buffer(text, length);
    return static_cast<minikin::MeasuredTextBuilder*>(builder)->build(buffer, hyphenation,
            layout, fastHyphenation, static_cast<minikin::MeasuredText*>(hint)).release();
}
// ABI-INTEROP: nFreeBuilder
extern "C" void native_hwui_measured_text_builder_release(void* builder) {
    delete static_cast<minikin::MeasuredTextBuilder*>(builder);
}
// ABI-INTEROP: nGetWidth
extern "C" float native_hwui_measured_text_get_width(const void* measured, int32_t start, int32_t end) {
    const auto* value = static_cast<const minikin::MeasuredText*>(measured);
    float width = 0.0f;
    for (int32_t index = start; index < end; ++index) { width += value->widths[index]; }
    return width;
}
// ABI-INTEROP: nGetCharWidthAt
extern "C" float native_hwui_measured_text_get_char_width(const void* measured, int32_t offset) {
    return static_cast<const minikin::MeasuredText*>(measured)->widths[offset];
}
// ABI-INTEROP: nGetBounds
extern "C" void native_hwui_measured_text_get_bounds(const void* measured,
        const uint16_t* text, size_t length, int32_t start, int32_t end, int32_t* bounds) {
    const auto rect = static_cast<const minikin::MeasuredText*>(measured)->getBounds(
            minikin::U16StringPiece(text, length), minikin::Range(start, end));
    const SkRect raw = SkRect::MakeLTRB(rect.mLeft, rect.mTop, rect.mRight, rect.mBottom);
    SkIRect rounded;
    raw.roundOut(&rounded);
    bounds[0] = rounded.fLeft;
    bounds[1] = rounded.fTop;
    bounds[2] = rounded.fRight;
    bounds[3] = rounded.fBottom;
}
// ABI-INTEROP: nGetExtent
extern "C" int64_t native_hwui_measured_text_get_extent(const void* measured,
        const uint16_t* text, size_t length, int32_t start, int32_t end) {
    const auto extent = static_cast<const minikin::MeasuredText*>(measured)->getExtent(
            minikin::U16StringPiece(text, length), minikin::Range(start, end));
    const int32_t ascent = SkScalarRoundToInt(extent.ascent);
    const int32_t descent = SkScalarRoundToInt(extent.descent);
    // Same observable original JNI packing, including the signed lower operand.
    const uint64_t upper = static_cast<uint64_t>(static_cast<uint32_t>(ascent)) << 32;
    return static_cast<int64_t>(upper | static_cast<uint64_t>(static_cast<int64_t>(descent)));
}
// ABI-INTEROP: nGetMemoryUsage
extern "C" int32_t native_hwui_measured_text_get_memory_usage(const void* measured) {
    return static_cast<int32_t>(static_cast<const minikin::MeasuredText*>(measured)->getMemoryUsage());
}
// ABI-INTEROP: releaseMeasuredParagraph
extern "C" void native_hwui_measured_text_release(void* measured) {
    delete static_cast<minikin::MeasuredText*>(measured);
}
// ABI-INTEROP: nInit
extern "C" void* native_hwui_line_breaker_create(int32_t strategy, int32_t hyphenation,
        bool justified, const int32_t* indents, size_t indentCount) {
    std::vector<float> values;
    if (indentCount != 0) { values.assign(indents, indents + indentCount); }
    return new minikin::android::StaticLayoutNative(static_cast<minikin::BreakStrategy>(strategy),
            static_cast<minikin::HyphenationFrequency>(hyphenation), justified, std::move(values));
}
// ABI-INTEROP: nFinish
extern "C" void native_hwui_line_breaker_release(void* breaker) {
    delete static_cast<minikin::android::StaticLayoutNative*>(breaker);
}
// ABI-INTEROP: nComputeLineBreaks
extern "C" void* native_hwui_line_breaker_compute(void* breaker, const uint16_t* text,
        size_t length, const void* measured, const NativeLineBreakParams* params) {
    const auto& arguments = *params;
    return new minikin::LineBreakResult(
            static_cast<minikin::android::StaticLayoutNative*>(breaker)->computeBreaks(
                    minikin::U16StringPiece(text, length),
                    *static_cast<const minikin::MeasuredText*>(measured),
                    arguments.first_width, arguments.first_line_count, arguments.rest_width,
                    arguments.indents_offset, arguments.tab_stops,
                    static_cast<int32_t>(arguments.tab_count), arguments.default_tab_stop));
}
// ABI-INTEROP: nGetLineCount
extern "C" int32_t native_hwui_line_breaker_line_count(const void* result) {
    return static_cast<int32_t>(static_cast<const minikin::LineBreakResult*>(result)->breakPoints.size());
}
// ABI-INTEROP: nGetLineBreakOffset
extern "C" int32_t native_hwui_line_breaker_line_offset(const void* result, int32_t index) {
    return static_cast<const minikin::LineBreakResult*>(result)->breakPoints[index];
}
// ABI-INTEROP: nGetLineWidth
extern "C" float native_hwui_line_breaker_line_width(const void* result, int32_t index) {
    return static_cast<const minikin::LineBreakResult*>(result)->widths[index];
}
// ABI-INTEROP: nGetLineAscent
extern "C" float native_hwui_line_breaker_line_ascent(const void* result, int32_t index) {
    return static_cast<const minikin::LineBreakResult*>(result)->ascents[index];
}
// ABI-INTEROP: nGetLineDescent
extern "C" float native_hwui_line_breaker_line_descent(const void* result, int32_t index) {
    return static_cast<const minikin::LineBreakResult*>(result)->descents[index];
}
// ABI-INTEROP: nGetLineFlag
extern "C" int32_t native_hwui_line_breaker_line_flags(const void* result, int32_t index) {
    return static_cast<const minikin::LineBreakResult*>(result)->flags[index];
}
// ABI-INTEROP: nReleaseResult
extern "C" void native_hwui_line_breaker_result_release(void* result) {
    delete static_cast<minikin::LineBreakResult*>(result);
}
// ABI-INTEROP: ubidi_setPara
extern "C" int32_t native_hwui_android_bidi(const uint16_t* text, int32_t length,
        uint8_t javaParaLevel, uint8_t* levels, uint8_t* paragraphLevel) {
    UErrorCode status = U_ZERO_ERROR;
    std::unique_ptr<UBiDi, decltype(&ubidi_close)> bidi(ubidi_openSized(length, 0, &status), ubidi_close);
    if (U_FAILURE(status)) { return static_cast<int32_t>(status); }
    const UBiDiLevel nativeLevel = javaParaLevel == 126 ? UBIDI_DEFAULT_LTR
            : javaParaLevel == 127 ? UBIDI_DEFAULT_RTL : javaParaLevel;
    // A zero-length Java char array is a valid non-null text value. ICU4C
    // requires a non-null address even with length0; it never reads this unit.
    static constexpr UChar empty = 0;
    ubidi_setPara(bidi.get(), length == 0 ? &empty : reinterpret_cast<const UChar*>(text),
            length, nativeLevel, nullptr, &status);
    if (U_FAILURE(status)) { return static_cast<int32_t>(status); }
    for (int32_t index = 0; index < length; ++index) { levels[index] = ubidi_getLevelAt(bidi.get(), index); }
    *paragraphLevel = ubidi_getParaLevel(bidi.get());
    return static_cast<int32_t>(status);
}
// ABI-INTEROP: u_errorName
extern "C" const char* native_hwui_android_bidi_error_name(int32_t status) {
    return u_errorName(static_cast<UErrorCode>(status));
}
