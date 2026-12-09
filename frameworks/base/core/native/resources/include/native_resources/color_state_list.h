// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Internal synchronous C boundary. No Rust objects or ownership cross this interface.
typedef struct NativeColorEntry {
    const int32_t* states;
    size_t state_count;
    uint32_t color;
} NativeColorEntry;

typedef struct NativeColorFacts {
    uint32_t default_color;
    bool is_opaque;
    bool can_apply_theme;
    uint32_t changing_configurations;
    uint32_t factory_changing_configurations;
} NativeColorFacts;

// Numeric projection of the shared TypedArray entry; flags are still native configuration bits.
typedef struct NativeColorAttribute {
    uint32_t data_type;
    uint32_t data;
    uint32_t native_configurations;
} NativeColorAttribute;

typedef struct NativeColorInflationSource {
    void* context;
    bool (*read_attributes)(void* context, const uint32_t* attributes, size_t count,
                            NativeColorAttribute* output, char* error, size_t capacity);
    // Load the exact selected TypedArray value through the original ResourcesImpl cache.
    void* (*load_color)(void* context, size_t index, char* error, size_t capacity);
} NativeColorInflationSource;

// Every returned handle retains a list instance; clone shares that same instance.
void* native_color_state_list_value_of(uint32_t color);
void* native_color_state_list_create(const NativeColorEntry* entries, size_t count);
void* native_color_state_list_clone(const void* value);
void native_color_state_list_release(void* value);
void* native_color_state_list_downgrade(const void* value);
void* native_color_state_list_upgrade(const void* weak);
void native_color_state_list_weak_release(void* weak);
NativeColorFacts native_color_state_list_facts(const void* value);
void native_color_state_list_set_base_configurations(const void* value, uint32_t configurations);
// Parser must be before the root. Its owner retains/closes it; no callback is retained.
void* native_color_state_list_inflate(void* parser, const NativeColorInflationSource* source,
                                     char* error, size_t capacity);
// Null states means a null state set, distinct from an empty non-null array.
// Actual API methods: output is read ONLY on null owned-CallbackFailure return.
void* native_color_state_list_for_state(const void* value, const uint32_t* states,
                                       size_t count, uint32_t fallback, uint32_t* output);
void* native_color_state_list_is_stateful(const void* value, bool* output);

#ifdef __cplusplus
}
#endif
