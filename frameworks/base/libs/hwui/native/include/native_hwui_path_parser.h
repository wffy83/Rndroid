/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stddef.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
// Android 14 GetStringUTFChars bytes (including ART's four-byte extension); length is
// the original UTF-16 count. Error bytes are borrowed only for the synchronous callback.
typedef void (*NativePathParserError)(void* context, const char* message, size_t length);
__attribute__((visibility("default"))) void* native_hwui_path_data_parse(const char* text, size_t length, void* context, NativePathParserError error);
__attribute__((visibility("default"))) bool native_hwui_path_parse_string(void* path,
        const char* text, size_t length, void* context, NativePathParserError error);
__attribute__((visibility("default"))) void* native_hwui_path_data_empty();
__attribute__((visibility("default"))) void native_hwui_path_from_data(void* path, const void* data);
__attribute__((visibility("default"))) bool native_hwui_path_data_can_morph(const void* from, const void* to);
__attribute__((visibility("default"))) void native_hwui_path_data_set(void* out, const void* source);
__attribute__((visibility("default"))) bool native_hwui_path_data_interpolate(void* out,
        const void* from, const void* to, float fraction);
__attribute__((visibility("default"))) void* native_hwui_path_data_copy(const void* data);
__attribute__((visibility("default"))) void native_hwui_path_data_destroy(void* data);
__attribute__((visibility("default"))) void native_hwui_path_parser_error_destroy(char* error);
#ifdef __cplusplus
}
#endif
