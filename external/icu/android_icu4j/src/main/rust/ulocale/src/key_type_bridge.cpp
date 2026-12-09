// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <unicode/utypes.h>
#include <unicode/locid.h>
#include <unicode/uloc.h>
#include <cstring>
#include <memory>
#include <new>
#include <limits>

extern "C" const char* native_icu_key_type_legacy_with_status(
        const char* key, const char* type, UErrorCode* status);

// Narrow APEX boundary only. Lookup, initialization, data and borrowed result storage
// stay in the original ICU4C KeyTypeData; no second map/cache or error conversion.
extern "C" const char* native_icu_key_type_legacy_bridge(
        const char* key, const char* type, UErrorCode* status) {
    return native_icu_key_type_legacy_with_status(key, type, status);
}

// Only likely-subtags inference. ULocale's rg/country precedence and defaults stay in Rust.
extern "C" int32_t native_icu_ulocale_likely_region_bridge(const char* name, void* context,
        void (*receive)(void*, const char*, size_t)) {
    UErrorCode status = U_ZERO_ERROR;
    icu::Locale locale = icu::Locale::createFromName(name);
    locale.addLikelySubtags(status);
    if (U_SUCCESS(status)) receive(context, locale.getCountry(), std::strlen(locale.getCountry()));
    return status;
}

// ABI-INTEROP: uloc_forLanguageTag
extern "C" int32_t native_icu_ulocale_language_tag_bridge(const char* tag, bool canonical,
        void* context, void (*receive)(void*, const char*, size_t)) {
    // Java ULocale.forLanguageTag accepts the parsed prefix. Locale::forLanguageTag
    // is stricter, so use the original C parser and deliberately ignore parsedLength.
    UErrorCode status = U_ZERO_ERROR;
    int32_t parsed = 0;
    int32_t length = uloc_forLanguageTag(tag, nullptr, 0, &parsed, &status);
    if (status == U_BUFFER_OVERFLOW_ERROR) status = U_ZERO_ERROR;
    if (U_FAILURE(status)) return status;
    if (length < 0 || length == std::numeric_limits<int32_t>::max()) return U_MEMORY_ALLOCATION_ERROR;
    auto name = std::unique_ptr<char[]>(new (std::nothrow) char[static_cast<size_t>(length) + 1]);
    if (!name) return U_MEMORY_ALLOCATION_ERROR;
    uloc_forLanguageTag(tag, name.get(), length + 1, &parsed, &status);
    if (U_FAILURE(status)) return status;
    icu::Locale locale = icu::Locale::createFromName(name.get());
    if (locale.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
    if (canonical) locale.canonicalize(status);
    if (U_FAILURE(status)) return status;
    length = uloc_toLanguageTag(locale.getName(), nullptr, 0, false, &status);
    if (status == U_BUFFER_OVERFLOW_ERROR) status = U_ZERO_ERROR;
    if (U_FAILURE(status)) return status;
    if (length < 0 || length == std::numeric_limits<int32_t>::max()) return U_MEMORY_ALLOCATION_ERROR;
    auto output = std::unique_ptr<char[]>(new (std::nothrow) char[static_cast<size_t>(length) + 1]);
    if (!output) return U_MEMORY_ALLOCATION_ERROR;
    length = uloc_toLanguageTag(locale.getName(), output.get(), length + 1, false, &status);
    if (U_SUCCESS(status)) receive(context, output.get(), static_cast<size_t>(length));
    return status;
}
