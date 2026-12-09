/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeFontAxis { uint32_t tag; float value; } NativeFontAxis;
typedef struct NativeFontBuffer {
    const void* address;
    int64_t capacity;
    void* owner;
    void (*release)(void*);
} NativeFontBuffer;
typedef void* (*NativeFontBuildFailure)(const char*, size_t);
typedef struct NativeFontBuildResult { void* font; void* failure; } NativeFontBuildResult;
typedef struct NativeFontFamilyBuildResult { void* family; void* failure; } NativeFontFamilyBuildResult;
// Transfers the same read-only ByteBuffer's owner to SkData on success. The failure
// callback is Font.Builder.build's original IllegalArgumentException throw site.
// API: M:android.graphics.fonts.Font.Builder#build()
__attribute__((visibility("default"))) NativeFontBuildResult native_hwui_font_build(NativeFontBuffer buffer, const char* path,
        const char* lang_tags, int32_t weight, bool italic, int32_t ttc_index,
        const NativeFontAxis* axes, size_t axis_count, NativeFontBuildFailure fail);
// API: M:android.graphics.fonts.Font.Builder#build()
__attribute__((visibility("default"))) void native_hwui_font_destroy(void* font);
// API: M:android.graphics.fonts.Font#getStyle()
__attribute__((visibility("default"))) uint32_t native_hwui_font_get_packed_style(const void* font);
// ABI-INTEROP: FontFamily_Builder_build
// Borrows the ordered live FontWrapper array synchronously. The result owns the
// same Minikin family; failure transfers the original Builder's Throwable lease.
__attribute__((visibility("default"))) NativeFontFamilyBuildResult native_hwui_font_family_build_system(
        const void* const* fonts, size_t count, const uint8_t* languages, size_t language_length,
        int32_t variant, bool custom_fallback, bool default_fallback, NativeFontBuildFailure fail);
// ABI-INTEROP: releaseFontFamily
__attribute__((visibility("default"))) void native_hwui_font_family_destroy(void* family);
#ifdef __cplusplus
}
#endif
