// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stddef.h>
#include <stdint.h>
#include "../../system_properties/include/native_system_properties_write.h"

#ifdef __cplusplus
extern "C" {
#endif
// Opaque per-instance handle. It must outlive calls and must not be released during a query.
void* native_property_cache_create(const char* property, const char* cache_name, size_t capacity);
void native_property_cache_release(void* cache);
// Original instance clear; preserves last nonce and does not invalidate the property.
void native_property_cache_clear(void* cache);
// AutoCorker owns no thread. Queued messages retain it through dispatch even after release.
void* native_property_auto_corker_create(const char* property, int32_t delay_ms);
void native_property_auto_corker_release(void* handle);
// 0 success, -1 property failure, -2 cork underflow, -4 Runtime enqueue failure (not false post).
int32_t native_property_auto_corker_cork(void* handle);

// Emit is synchronous; bytes are borrowed only for the call. present=0 is a null result,
// distinct from present=1,length=0. Recompute must emit exactly once on success and cannot
// retain emit/context. Query does not cache null or failed results. Neither callback runs
// under a cache/global/cork lock. Keys encode equality only; recompute_context retains query
// inputs excluded from equality (PermissionQuery.pid, for example).
typedef int32_t (*native_property_cache_emit)(void*, const uint8_t*, size_t, uint8_t);
typedef int32_t (*native_property_cache_recompute)(void*, native_property_cache_emit, void*);
int32_t native_property_cache_query(void* cache, const uint8_t* key, size_t key_length,
        uint8_t bypass, native_property_cache_recompute recompute, void* recompute_context,
        native_property_cache_emit output, void* output_context);
void native_property_cache_disable_local(const char* cache_name);
// Transfers the FIRST original property-write exception after five failed attempts.
native_system_properties_write_result native_property_cache_invalidate(const char* property);
// These older cork surfaces still carry codes; they do not claim complete exception transport.
int32_t native_property_cache_cork(const char* property);
int32_t native_property_cache_uncork(const char* property);
#ifdef __cplusplus
}
#endif
