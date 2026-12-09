/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <cstddef>
#include <cstdint>

// Original StaticLayoutNative.computeBreaks argument family, synchronous borrow.
// Text, measured peer and tab storage remain live throughout the same native call.
struct NativeLineBreakParams {
    float first_width;
    int32_t first_line_count;
    float rest_width;
    const float* tab_stops;
    size_t tab_count;
    float default_tab_stop;
    int32_t indents_offset;
};

#define HWUI_TEXT_EXPORT __attribute__((visibility("default")))
extern "C" {
HWUI_TEXT_EXPORT void* native_hwui_measured_text_builder_create();
HWUI_TEXT_EXPORT void native_hwui_measured_text_builder_add_style(void* builder, void* paint,
        int32_t line_break_style, int32_t line_break_word_style, int32_t start, int32_t end, bool rtl);
HWUI_TEXT_EXPORT void native_hwui_measured_text_builder_add_replacement(void* builder, void* paint,
        int32_t start, int32_t end, float width);
HWUI_TEXT_EXPORT void* native_hwui_measured_text_builder_build(void* builder, void* hint,
        const uint16_t* text, size_t length, bool hyphenation, bool layout, bool fast_hyphenation);
HWUI_TEXT_EXPORT void native_hwui_measured_text_builder_release(void* builder);
HWUI_TEXT_EXPORT float native_hwui_measured_text_get_width(const void* measured, int32_t start, int32_t end);
HWUI_TEXT_EXPORT float native_hwui_measured_text_get_char_width(const void* measured, int32_t offset);
HWUI_TEXT_EXPORT void native_hwui_measured_text_get_bounds(const void* measured,
        const uint16_t* text, size_t length, int32_t start, int32_t end, int32_t* bounds);
HWUI_TEXT_EXPORT int64_t native_hwui_measured_text_get_extent(const void* measured,
        const uint16_t* text, size_t length, int32_t start, int32_t end);
HWUI_TEXT_EXPORT int32_t native_hwui_measured_text_get_memory_usage(const void* measured);
HWUI_TEXT_EXPORT void native_hwui_measured_text_release(void* measured);
HWUI_TEXT_EXPORT void* native_hwui_line_breaker_create(int32_t strategy, int32_t hyphenation,
        bool justified, const int32_t* indents, size_t indent_count);
HWUI_TEXT_EXPORT void native_hwui_line_breaker_release(void* breaker);
HWUI_TEXT_EXPORT void* native_hwui_line_breaker_compute(void* breaker, const uint16_t* text,
        size_t length, const void* measured, const NativeLineBreakParams* params);
// These original Result getters are unchecked JNI array-field readers. The
// Native caller must provide the original live result and a valid line index;
// no invented range exception, fake zero or alternative LineBreakResult exists.
HWUI_TEXT_EXPORT int32_t native_hwui_line_breaker_line_count(const void* result);
HWUI_TEXT_EXPORT int32_t native_hwui_line_breaker_line_offset(const void* result, int32_t index);
HWUI_TEXT_EXPORT float native_hwui_line_breaker_line_width(const void* result, int32_t index);
HWUI_TEXT_EXPORT float native_hwui_line_breaker_line_ascent(const void* result, int32_t index);
HWUI_TEXT_EXPORT float native_hwui_line_breaker_line_descent(const void* result, int32_t index);
HWUI_TEXT_EXPORT int32_t native_hwui_line_breaker_line_flags(const void* result, int32_t index);
HWUI_TEXT_EXPORT void native_hwui_line_breaker_result_release(void* result);
// Original AndroidBidi's Java ICU levels use 126/127 for default directions;
// this same-owner adapter maps them to ICU4C's 254/255. ICU positive error codes
// transfer failure facts; zero/negative codes mean U_SUCCESS, not guessed success.
HWUI_TEXT_EXPORT int32_t native_hwui_android_bidi(const uint16_t* text, int32_t length,
        uint8_t java_para_level, uint8_t* levels, uint8_t* paragraph_level);
HWUI_TEXT_EXPORT const char* native_hwui_android_bidi_error_name(int32_t status);
}
#undef HWUI_TEXT_EXPORT
