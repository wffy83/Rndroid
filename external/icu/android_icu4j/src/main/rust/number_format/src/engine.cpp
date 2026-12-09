// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Internal bridge only: the engine and data remain in shared AOSP ICU4C.
#include <stdint.h>
#include <unicode/decimfmt.h>
#include <unicode/dcfmtsym.h>
#include <unicode/fmtable.h>
#include <unicode/numfmt.h>
#include <unicode/numberformatter.h>

using icu::DecimalFormat;
using icu::Formattable;
using icu::NumberFormat;

namespace {
DecimalFormat* decimal(NumberFormat* value) {
    return value->getDynamicClassID() == DecimalFormat::getStaticClassID()
        ? static_cast<DecimalFormat*>(value) : nullptr;
}
void check(NumberFormat* value, UErrorCode& status) {
    if (value == nullptr) {
        status = U_MEMORY_ALLOCATION_ERROR;
    } else if (auto* df = decimal(value)) {
        const auto* formatter = df->toNumberFormatter(status);
        if (formatter != nullptr) formatter->copyErrorTo(status);
    }
}
}
extern "C" {
void* native_icu_nf_engine_create(const char* locale, const char* numbers, int32_t choice,
        int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    // Caller resolves Android FORMAT/GENERAL fallback; never use ICU4C default.
    auto resolved = icu::Locale::createFromName(locale);
    resolved.setKeywordValue("numbers", numbers, status);
    // ICU4J choices are not ICU4C UNumberFormatStyle enum values.
    UNumberFormatStyle style;
    switch (choice) {
        case 0: style = UNUM_DECIMAL; break;
        case 1: style = UNUM_CURRENCY; break;
        case 2: style = UNUM_PERCENT; break;
        default: *error = U_ILLEGAL_ARGUMENT_ERROR; return nullptr; // Internal ABI contract.
    }
    auto* value = NumberFormat::createInstance(resolved, style, status);
    if (U_SUCCESS(status) && value != nullptr) {
        // ICU4J DecimalFormat defaults to lenient. RBNF has its own default.
        if (auto* df = decimal(value)) df->setLenient(true);
        check(value, status);
    } else if (U_SUCCESS(status)) {
        status = U_MEMORY_ALLOCATION_ERROR;
    }
    *error = status;
    if (U_FAILURE(status)) { delete value; return nullptr; }
    return value;
}
void* native_icu_nf_engine_clone(const void* value, int32_t* error) {
    auto* copy = static_cast<const NumberFormat*>(value)->clone();
    UErrorCode status = U_ZERO_ERROR;
    check(copy, status);
    *error = status;
    if (U_FAILURE(status)) { delete copy; return nullptr; }
    return copy;
}
void native_icu_nf_engine_release(void* value) {
    delete static_cast<NumberFormat*>(value);
}
int32_t native_icu_nf_engine_integer(void* value, bool only) {
    auto* format = static_cast<NumberFormat*>(value);
    format->setParseIntegerOnly(only);
    UErrorCode status = U_ZERO_ERROR;
    check(format, status);
    return status;
}
// Factory-clone adjustment only. Rust retains the original nullable Currency object.
// For ICU4J's null property, CustomSymbolCurrency.resolve uses the existing Symbols currency;
// model that effective engine input without replacing the original Symbols with XXX/defaults.
bool native_icu_nf_engine_missing_currency_symbol(void* value) {
    auto* df = decimal(static_cast<NumberFormat*>(value));
    if (df == nullptr) return false;
    const auto& symbol = df->getDecimalFormatSymbols()->getConstSymbol(
        icu::DecimalFormatSymbols::kIntlCurrencySymbol);
    return symbol.length() == 2 && symbol.charAt(0) == 0x00a4 && symbol.charAt(1) == 0x00a4;
}
int32_t native_icu_nf_engine_factory_currency(void* value, const uint16_t* iso,
        bool normalizeMissingSymbol) {
    auto* format = static_cast<NumberFormat*>(value);
    UErrorCode status = U_ZERO_ERROR;
    if (iso != nullptr) {
        format->setCurrency(reinterpret_cast<const char16_t*>(iso), status);
    } else if (auto* df = decimal(format)) {
        icu::DecimalFormatSymbols symbols(*df->getDecimalFormatSymbols());
        auto effective = symbols.getConstSymbol(icu::DecimalFormatSymbols::kIntlCurrencySymbol);
        if (effective.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
        // ICU4C's uninitialized international-symbol sentinel is two currency signs;
        // ICU4J setCurrencyOrNull(null) uses "XXX" while retaining a null Currency object.
        if (normalizeMissingSymbol) {
            effective = icu::UnicodeString(u"XXX");
            symbols.setSymbol(icu::DecimalFormatSymbols::kIntlCurrencySymbol, effective);
        }
        const auto* code = effective.getTerminatedBuffer();
        if (code == nullptr) return U_MEMORY_ALLOCATION_ERROR;
        df->setCurrency(code, status);
        // Null must not mutate symbols. The instance has not escaped its factory yet.
        df->setDecimalFormatSymbols(symbols);
    } else {
        format->setCurrency(nullptr, status);
    }
    if (U_SUCCESS(status)) check(format, status);
    return status;
}
// Original caller's DecimalFormat cast followed by synchronized toPattern. Do not format
// an example number or return an empty pattern when the object is RuleBasedNumberFormat.
int32_t native_icu_nf_engine_pattern(const void* value, void* context,
        bool (*receive)(void*, const uint16_t*, int32_t)) {
    auto* format = decimal(const_cast<NumberFormat*>(static_cast<const NumberFormat*>(value)));
    if (format == nullptr) return 1;
    icu::UnicodeString pattern;
    format->toPattern(pattern);
    if (pattern.isBogus()) return 2;
    return receive(context, reinterpret_cast<const uint16_t*>(pattern.getBuffer()), pattern.length())
        ? 0 : 3;
}
struct NativeNumberParse {
    int32_t status;
    int32_t index;
    int32_t error_index;
    bool found;
    bool decimal;
    // 0 exact integer, 1 exact decimal text, 2 binary double (RBNF or special).
    int32_t kind;
    int64_t integer;
    double floating;
};
void native_icu_nf_engine_parse(void* value, const uint16_t* text, int32_t length,
        int32_t start, NativeNumberParse* out, void* context,
        void (*decimal_text)(void*, const char*, int32_t)) {
    *out = {0, start, -1, false, false, 0, 0, 0.0};
    auto* format = static_cast<NumberFormat*>(value);
    auto* df = decimal(format);
    out->decimal = df != nullptr;
    UErrorCode status = U_ZERO_ERROR;
    // Borrow the caller's UTF-16 for this synchronous call; no JNI/string copy.
    icu::UnicodeString input(false, text, length);
    icu::ParsePosition position(start);
    Formattable number;
    if (df != nullptr) df->parseWithStatus(input, number, position, status);
    else format->parse(input, number, position);
    out->index = position.getIndex();
    out->error_index = position.getErrorIndex();
    out->found = out->index != start && out->error_index < 0 && U_SUCCESS(status);
    if (out->found) {
        if (number.getType() == Formattable::kLong) {
            out->integer = number.getLong();
        } else if (number.getType() == Formattable::kInt64) {
            out->integer = number.getInt64();
        } else if (df == nullptr) {
            out->kind = 2;
            out->floating = number.getDouble(status);
        } else {
            // getDouble alone loses exact parsed decimals (including overflow).
            // The original Formattable retains its DecimalQuantity.
            out->kind = 1;
            out->floating = number.getDouble(status);
            auto exact = number.getDecimalNumber(status);
            if (U_SUCCESS(status)) decimal_text(context, exact.data(), exact.length());
        }
    }
    out->status = status;
}
}
