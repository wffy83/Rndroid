// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <stdint.h>
#include <cstring>
#include <initializer_list>
#include <unicode/unistr.h>
#include <unicode/dcfmtsym.h>
#include <unicode/numsys.h>
#include <unicode/ucurr.h>
#include "charstr.h"
#include "uresimp.h"

namespace {
// ICU4J's Android bridge additionally reads "list". ICU4C's public Symbols
// intentionally exposes ';' instead, so reuse its resource machinery, not that getter.
constexpr const char* kKeys[] = {"decimal", "group", "percentSign", "minusSign",
    "plusSign", "exponential", "perMille", "infinity", "nan", "currencyDecimal",
    "currencyGroup", "superscriptingExponent", "approximatelySign", "list"};
using Emit = bool (*)(void*, int32_t, const uint16_t*, int32_t);
struct AndroidSymbolsSink final : icu::ResourceSink {
    void* context;
    Emit emit;
    uint32_t seen = 0;
    AndroidSymbolsSink(void* context, Emit emit) : context(context), emit(emit) {}
    void put(const char* key, icu::ResourceValue& value, UBool,
             UErrorCode& status) override {
        auto table = value.getTable(status);
        if (U_FAILURE(status)) return;
        for (int32_t j = 0; table.getKeyAndValue(j, key, value); ++j) {
            for (int32_t i = 0; i < 14; ++i) {
                if (std::strcmp(key, kKeys[i]) != 0 || (seen & (1u << i))) continue;
                auto text = value.getUnicodeString(status);
                if (U_FAILURE(status)) return;
                if (!emit(context, i, reinterpret_cast<const uint16_t*>(text.getBuffer()),
                          text.length())) {
                    status = U_MEMORY_ALLOCATION_ERROR;
                    return;
                }
                seen |= 1u << i;
                break;
            }
        }
    }
};
}

// Explicit canonical locale and original NumberingSystem-selected name. No default
// locale, extra cache or copied ICU engine. -1 denotes the bundle's valid locale.
extern "C" int32_t native_icu_decimal_symbols_engine_data(
        const char* locale, const char* numbers, void* context, Emit emit, bool constructInstance,
        const char* requestedLocale) {
    UErrorCode status = U_ZERO_ERROR;
    if (constructInstance) {
        icu::LocalPointer<icu::NumberingSystem> ns(icu::NumberingSystem::createInstanceByName(numbers, status));
        if (U_FAILURE(status)) return status;
        // The real Symbols instance completes currency/spacing construction. This is
        // not an example NumberFormat or a zero-digit-only preflight.
        icu::DecimalFormatSymbols symbols(icu::Locale::createFromName(locale), *ns, status);
        if (U_FAILURE(status)) return status;
        // A malformed requested currency is checked by the Rust producer only
        // after this original spacing construction. Never query it as a substitute.
        if (requestedLocale == nullptr) return status;
        // Android's resource fallback and requested Currency are separate facts.
        // This mature API honors currency/rg while keeping ICU4C's global default unused.
        UChar currency[4];
        UErrorCode currencyStatus = U_ZERO_ERROR;
        const int32_t currencyLength = ucurr_forLocale(requestedLocale, currency, 4, &currencyStatus);
        if (U_FAILURE(currencyStatus) && currencyStatus != U_MISSING_RESOURCE_ERROR) return currencyStatus;
        if (U_SUCCESS(currencyStatus) && currencyLength == 3) {
            symbols.setCurrency(currency, status);
            if (U_FAILURE(status)) return status;
        }
        // Original setCurrencyOrNull(null) leaves cached monetary separators intact.
        if (U_FAILURE(currencyStatus) || currencyLength != 3) return status;
        for (int32_t index : {9, 10}) {
            const auto kind = index == 9 ? icu::DecimalFormatSymbols::kMonetarySeparatorSymbol
                : icu::DecimalFormatSymbols::kMonetaryGroupingSeparatorSymbol;
            const auto& value = symbols.getConstSymbol(kind);
            if (value.isBogus() || !emit(context, index,
                    reinterpret_cast<const uint16_t*>(value.getBuffer()), value.length())) {
                return U_MEMORY_ALLOCATION_ERROR;
            }
        }
        return status;
    }
    icu::LocalUResourceBundlePointer resource(ures_open(nullptr, locale, &status));
    if (U_FAILURE(status)) return status;
    const char* valid = ures_getLocaleByType(resource.getAlias(), ULOC_VALID_LOCALE, &status);
    if (U_FAILURE(status)) return status;
    icu::UnicodeString validText(valid, -1, US_INV);
    if (validText.isBogus() || !emit(context, -1,
            reinterpret_cast<const uint16_t*>(validText.getBuffer()), validText.length())) {
        return U_MEMORY_ALLOCATION_ERROR;
    }
    icu::CharString path;
    path.append("NumberElements/", status).append(numbers, status).append("/symbols", status);
    AndroidSymbolsSink sink(context, emit);
    ures_getAllItemsWithFallback(resource.getAlias(), path.data(), sink, status);
    // Original first lookup alone catches MissingResourceException.
    if (status == U_MISSING_RESOURCE_ERROR) status = U_ZERO_ERROR;
    if (U_FAILURE(status)) return status;
    if (sink.seen != ((1u << 14) - 1) && std::strcmp(numbers, "latn") != 0) {
        ures_getAllItemsWithFallback(resource.getAlias(), "NumberElements/latn/symbols", sink, status);
    }
    // Missing values/defaults, including Android's original list bounds failure,
    // are handled by the Rust Symbols owner, not silently synthesized here.
    return status;
}
