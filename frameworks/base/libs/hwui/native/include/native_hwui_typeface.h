/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeTypefaceResult {
    void* native;
    int32_t style;
    int32_t weight;
} NativeTypefaceResult;

// ABI-INTEROP: Typeface_createFromTypefaceWithVariation
__attribute__((visibility("default"))) NativeTypefaceResult native_hwui_typeface_create_variation(
        const void* base, const uint32_t* tags, const float* values, size_t count);
// ABI-INTEROP: Typeface_getSupportedAxes
__attribute__((visibility("default"))) size_t native_hwui_typeface_supported_axis_count(const void* face);
// ABI-INTEROP: Typeface_getSupportedAxes
__attribute__((visibility("default"))) void native_hwui_typeface_supported_axes(const void* face, int32_t* axes);

// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int)
__attribute__((visibility("default"))) NativeTypefaceResult native_hwui_typeface_create_relative(const void* base, int32_t style);
// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
__attribute__((visibility("default"))) NativeTypefaceResult native_hwui_typeface_create_weighted(const void* base, int32_t weight, bool italic);
// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
__attribute__((visibility("default"))) void native_hwui_typeface_destroy(void* face);
// ABI-INTEROP: Typeface_createFromArray
// Synchronously borrows actual FontFamilyWrapper objects; the returned Typeface
// owns its original shared FontCollection and uses both font-table style sentinels.
__attribute__((visibility("default"))) NativeTypefaceResult native_hwui_typeface_create_from_families(
        const void* const* families, size_t count);
// ABI-INTEROP: Typeface_createWeightAlias
__attribute__((visibility("default"))) NativeTypefaceResult native_hwui_typeface_create_weight_alias(
        const void* base, int32_t weight);
// ABI-INTEROP: Typeface_setDefault
// The Rust Typeface default field retains this same Typeface across later HWUI calls.
__attribute__((visibility("default"))) void native_hwui_typeface_set_default(const void* face);
// ABI-INTEROP: Typeface_registerGenericFamily
__attribute__((visibility("default"))) void native_hwui_typeface_register_generic_family(
        const uint8_t* name, size_t length, const void* face);
// ABI-INTEROP: Typeface_writeTypefaces
// Original Minikin encoding, including the absolute writer position. A null
// buffer measures size; a real buffer has that size and the original alignment.
__attribute__((visibility("default"))) size_t native_hwui_typeface_write(
        void* buffer, uint32_t position, const void* const* faces, size_t count);
// ABI-INTEROP: Typeface_readTypefaces
// Buffer remains mapped for every returned collection. emit adopts each face.
__attribute__((visibility("default"))) bool native_hwui_typeface_read(
        const void* buffer, uint32_t position, void* context,
        bool (*emit)(void*, NativeTypefaceResult));
// ABI-INTEROP: Typeface_addFontCollection
__attribute__((visibility("default"))) void native_hwui_typeface_add_font_collection(const void* face);

// Original Typeface static initialization of the shared native caches.
__attribute__((visibility("default"))) void native_hwui_typeface_warm_up_font_file(const char* path);
__attribute__((visibility("default"))) void native_hwui_typeface_register_locale_list(const char* tags);
#ifdef __cplusplus
}
#endif
