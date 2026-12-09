// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef uint16_t* (*NativeStringBlockAllocate)(void*, size_t);
typedef bool (*NativeStringBlockStyle)(void*, const int32_t*, size_t);
__attribute__((visibility("default")))
void* native_string_block_create(const uint8_t* data, size_t length);
__attribute__((visibility("default")))
void native_string_block_destroy(void* pool);
__attribute__((visibility("default")))
int32_t native_string_block_size(const void* pool);
__attribute__((visibility("default")))
int32_t native_string_block_string(const void* pool, int32_t index,
    NativeStringBlockAllocate allocate, void* context);
__attribute__((visibility("default")))
bool native_string_block_style(const void* pool, int32_t index,
    NativeStringBlockStyle emit, void* context);
__attribute__((visibility("default")))
const void* native_apk_assets_string_pool(const void* peer);
__attribute__((visibility("default")))
bool native_apk_assets_is_up_to_date(const void* peer);
#ifdef __cplusplus
}
#endif
