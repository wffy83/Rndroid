// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <memory>
#include <unicode/dtfmtsym.h>
#include <unicode/locid.h>

// GregorianCalendar.class selects "gregorian", independently of the locale's ca keyword.
// Explicit canonical locale only: ICU4C's global defaults are never consulted here.
extern "C" void* native_icu_date_symbols_engine_create(const char* locale, int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    // ICU UObject's nonthrowing allocator supplies its own operator new.
    std::unique_ptr<icu::DateFormatSymbols> symbols(new
        icu::DateFormatSymbols(icu::Locale::createFromName(locale), "gregorian", status));
    if (!symbols) status = U_MEMORY_ALLOCATION_ERROR;
    *error = status;
    return U_SUCCESS(status) ? symbols.release() : nullptr;
}
extern "C" int32_t native_icu_date_symbols_engine_strings(
        const void* object, int32_t kind, int32_t context, int32_t width, void* receiver,
        bool (*emit)(void*, int32_t, int32_t, const uint16_t*, int32_t)) {
    const auto& symbols = *static_cast<const icu::DateFormatSymbols*>(object);
    int32_t count = 0;
    const icu::UnicodeString* values = nullptr;
    if (kind == 0) values = symbols.getAmPmStrings(count);
    else if (kind == 3) values = symbols.getEras(count);
    else {
        // ICU4J and ICU4C currently agree on FORMAT/STANDALONE and these three widths.
        // Validate the internal contract rather than letting an invalid enum index data.
        if (context < 0 || context > 1 || width < 0 || width > 2) return U_ILLEGAL_ARGUMENT_ERROR;
        auto c = static_cast<icu::DateFormatSymbols::DtContextType>(context);
        auto w = static_cast<icu::DateFormatSymbols::DtWidthType>(width);
        if (kind == 1) values = symbols.getMonths(count, c, w);
        else if (kind == 2) values = symbols.getWeekdays(count, c, w);
        else return U_ILLEGAL_ARGUMENT_ERROR;
    }
    if (!values) return U_MISSING_RESOURCE_ERROR;
    for (int32_t i = 0; i < count; ++i) {
        if (values[i].isBogus()) return U_MEMORY_ALLOCATION_ERROR;
        if (!emit(receiver, i, count, reinterpret_cast<const uint16_t*>(values[i].getBuffer()),
                  values[i].length())) return U_MEMORY_ALLOCATION_ERROR;
    }
    return U_ZERO_ERROR;
}
extern "C" void native_icu_date_symbols_engine_release(void* object) {
    delete static_cast<icu::DateFormatSymbols*>(object);
}
