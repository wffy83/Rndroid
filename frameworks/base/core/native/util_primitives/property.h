// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

// Canonical owning reference layout. The original issuer alone interprets data.
typedef struct {
    const void *data;
    void (*retain)(const void *);
    void (*release)(const void *);
} NativePropertyReference;
typedef struct { const uint16_t *data; size_t length; } NativePropertyText;
typedef struct { NativePropertyText text; NativePropertyReference storage; } NativePropertyOwnedText;
// One owned canonical failure, or null success. stage=0 for direct Property
// overrides and pre-invocation/field failures; stage=1 only for the original
// named METHOD BODY's canonical cause; stage=2 for actual IllegalAccess.
typedef struct { void *failure; uint8_t stage; } NativePropertyCallResult;
typedef void *(*NativePropertyMetadata)(const void *, NativePropertyOwnedText *);
typedef struct {
    NativePropertyReference issuer;
    NativePropertyCallResult (*get)(const void *, const NativePropertyReference *, void *);
    NativePropertyCallResult (*set)(const void *, const NativePropertyReference *, const void *);
    NativePropertyMetadata get_name;
    NativePropertyMetadata get_type;
    void *(*is_read_only)(const void *, bool *);
} NativePropertyCallbacks;
typedef struct {
    // Null matching means a found member whose actual type differs. The typed
    // host/value constructor checks exact type or underlying primitive→boxed,
    // never reference assignability/numeric widening. underlying_type is its
    // real diagnostic type even when matching is nonnull (null requested type).
    const NativePropertyCallbacks *matching;
    NativePropertyText underlying_type;
} NativePropertyCandidate;
typedef struct {
    const NativePropertyCandidate *get;
    const NativePropertyCandidate *is;
    const NativePropertyCandidate *field;
} NativePropertyCandidates;
typedef struct {
    NativePropertyReference issuer;
    void *(*resolve)(const void *, NativePropertyText, NativePropertyCandidates *);
} NativePropertyFactory;

// These constructors BORROW callbacks/factory and clone the selected issuer.
// The issuer pairs the concrete target/value ABI with the original callbacks.
// Type text is Native declaration metadata; it does not construct a Class or
// authorize a cast. An of factory belongs to ONE actual typed host/value pair.
// It exposes public inherited getX/isX/field candidates without invoking them;
// the owner preserves the getter's exact parameter type when selecting setX.
void *native_util_property_create(NativePropertyText type, NativePropertyText name,
    const NativePropertyCallbacks *, NativePropertyReference *output);
void *native_util_property_of(NativePropertyText type, NativePropertyText name,
    const NativePropertyFactory *, NativePropertyReference *output);
// Success transfers a text storage reference, released with storage.release.
// Null text is distinct from empty text. No Rust/Java String layout is exposed.
void *native_util_property_name(const void *, NativePropertyOwnedText *output);
void *native_util_property_type(const void *, NativePropertyOwnedText *output);
void *native_util_property_is_read_only(const void *, bool *output);
// The actual typed constructor defines the value-slot ABI/ownership. Generic
// Property passes slots directly; it does not reinterpret or box the values.
// All calls are synchronous. On failure get leaves output uninitialized.
void *native_util_property_get(const void *, const NativePropertyReference *target, void *output);
void *native_util_property_set(const void *, const NativePropertyReference *target, const void *input);

typedef struct { bool present; float value; } NativePropertyNullableFloat;
typedef struct { bool present; int32_t value; } NativePropertyNullableInt;
typedef struct {
    NativePropertyReference issuer;
    void *(*get)(const void *, const NativePropertyReference *, NativePropertyNullableFloat *);
    void *(*set_value)(const void *, const NativePropertyReference *, float);
    NativePropertyMetadata get_name;
    NativePropertyMetadata get_type;
    void *(*is_read_only)(const void *, bool *);
} NativeFloatPropertyCallbacks;
typedef struct {
    NativePropertyReference issuer;
    void *(*get)(const void *, const NativePropertyReference *, NativePropertyNullableInt *);
    void *(*set_value)(const void *, const NativePropertyReference *, int32_t);
    NativePropertyMetadata get_name;
    NativePropertyMetadata get_type;
    void *(*is_read_only)(const void *, bool *);
} NativeIntPropertyCallbacks;
// Scalar constructors CONSUME callbacks. get/set use the corresponding nullable
// scalar above. null input or present=false fails while unboxing, before setValue.
void *native_util_float_property_create(NativePropertyText name, NativeFloatPropertyCallbacks, NativePropertyReference *output);
void *native_util_int_property_create(NativePropertyText name, NativeIntPropertyCallbacks, NativePropertyReference *output);
void *native_util_float_property_set_value(const void *, const NativePropertyReference *, float);
void *native_util_int_property_set_value(const void *, const NativePropertyReference *, int32_t);
#ifdef __cplusplus
}
#endif
