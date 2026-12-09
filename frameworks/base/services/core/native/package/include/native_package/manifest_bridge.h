// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// One decoded AndroidManifest.xml attribute. Strings are valid only during the callback.
struct NativePackageManifestAttribute {
    const char* namespace_uri;
    const char* name;
    const char* string_value;
    uint32_t data_type;
    uint32_t data;
    // Original resource identifier before resolution, or zero for an inline value / @null.
    uint32_t reference_id;
    bool resolved;
    // True when the compiled attribute originally held a resource reference. The resolved value
    // is still returned above, but manifest fields read through TypedArray#getNonResourceString
    // must distinguish an inline string from a reference.
    bool was_reference;
    // Resolved string-array values when the original reference names a string-array resource.
    // The pointer array and its strings are valid only during the callback. `string_array_resolved`
    // distinguishes an empty resolved array from a non-array resource reference.
    const char* const* string_array_values;
    size_t string_array_value_count;
    bool string_array_resolved;
    // TypedValue diagnostics: Java cookie (-1 for inline/invalid), final resolved resource ID.
    int32_t asset_cookie;
    uint32_t resolved_resource_id;
};

enum NativePackageManifestEventType {
    NATIVE_PACKAGE_MANIFEST_START_ELEMENT = 1,
    NATIVE_PACKAGE_MANIFEST_END_ELEMENT = 2,
};

typedef bool (*NativePackageManifestCallback)(
        void* context, int32_t event_type, const char* element_name,
        const struct NativePackageManifestAttribute* attributes, size_t attribute_count);

// Decodes the compiled manifest selected by manifest_apk. base_apk may name the same APK; for a
// split it names the package base so resource references resolve against the installed package.
// Android borrows the actual process-shared system_apks for the entire call; it never
// reopens framework_res_apk. Host fixtures use framework_res_apk instead (possibly empty).
// resources_sdk is the original Build.VERSION.RESOURCES_SDK_INT configuration.
//
// Returns zero on success and writes a diagnostic to error_buffer on failure.
int32_t native_package_decode_manifest(const char* framework_res_apk,
                                       const void* const* system_apks, size_t system_apk_count,
                                       int32_t resources_sdk, const char* base_apk,
                                       const char* manifest_apk,
                                       NativePackageManifestCallback callback, void* context,
                                       char* error_buffer, size_t error_buffer_size);

// Reads one target package's compiled overlayable declaration. Returns 1 when the named
// overlayable exists (actor is an empty string when no actor was declared), 0 when it does not
// exist, and -1 on an APK/resources error. The callback string is valid only during the call.
// A null overlayable name checks whether any overlayable is defined and skips the callback.
typedef bool (*NativePackageOverlayableActorCallback)(void* context, const char* actor);
int32_t native_package_read_overlayable_actor(const char* target_apk, const char* overlayable_name,
                                              NativePackageOverlayableActorCallback callback,
                                              void* context, char* error_buffer,
                                              size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
