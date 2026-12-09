// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <stdint.h>
#include <unicode/simpletz.h>
extern "C" {
void* native_icu_simple_fixed_engine_create(int32_t raw, const uint16_t* id, int32_t length) {
    // Own the caller's UTF-16 before passing it to the persistent zone;
    // do not rely on propagation rules for UnicodeString read-only aliases.
    icu::UnicodeString name(id, length);
    if (name.isBogus()) return nullptr;
    return new icu::SimpleTimeZone(raw, name);
}
void* native_icu_simple_fixed_engine_clone(const void* zone) {
    return static_cast<const icu::SimpleTimeZone*>(zone)->clone();
}
void native_icu_simple_fixed_engine_release(void* zone) {
    delete static_cast<icu::SimpleTimeZone*>(zone);
}
void native_icu_simple_fixed_engine_id(const void* zone, void* context,
        void (*receive)(void*, const uint16_t*, int32_t)) {
    icu::UnicodeString name;
    static_cast<const icu::SimpleTimeZone*>(zone)->getID(name);
    receive(context, reinterpret_cast<const uint16_t*>(name.getBuffer()), name.length());
}
int32_t native_icu_simple_fixed_engine_offsets(const void* zone, int64_t date, bool local, int32_t* offsets) {
    UErrorCode status = U_ZERO_ERROR;
    static_cast<const icu::TimeZone*>(static_cast<const icu::SimpleTimeZone*>(zone))
        ->getOffset(static_cast<UDate>(date), local, offsets[0], offsets[1], status);
    return status;
}
}
