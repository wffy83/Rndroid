// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original android.icu.text.CaseMap/Edits language boundary. Algorithms and
// data remain in the SAME AOSP ICU4C shared libraries, not an APP/Frame copy.
#ifdef U_SHOW_CPLUSPLUS_API
#undef U_SHOW_CPLUSPLUS_API
#endif
#define U_SHOW_CPLUSPLUS_API 1
#include <unicode/casemap.h>
#include <unicode/edits.h>
#include <cstdint>
#include <memory>
#include <new>

// Original engine's language-only data/algorithm supplier. No private tables
// or algorithms are copied into this platform shim, CoreIcu, Frame or APP.
extern "C" bool native_icuuc_case_upper_fast(uint16_t, int32_t, int32_t*);
extern "C" int32_t native_icuuc_case_type(int32_t);
extern "C" int32_t native_icuuc_case_upper_full(int32_t, int32_t, void*,
        int32_t (*)(void*, int8_t),
        bool (*)(void*, const uint16_t*, int32_t, int32_t, int32_t, uint8_t));
extern "C" uint32_t native_icuuc_greek_letter_data(int32_t);
extern "C" uint32_t native_icuuc_greek_diacritic_data(int32_t);

#pragma GCC visibility push(default)
// ABI-INTEROP: Edits
extern "C" void* native_icu_edits_new() { return new icu::Edits(); }
// ABI-INTEROP: Edits::~Edits
extern "C" void native_icu_edits_delete(void* edits) { delete static_cast<icu::Edits*>(edits); }
// ABI-INTEROP: Edits::reset
extern "C" void native_icu_edits_reset(void* edits) { static_cast<icu::Edits*>(edits)->reset(); }
// ABI-INTEROP: hasChanges
extern "C" bool native_icu_edits_has_changes(const void* edits) {
    return static_cast<const icu::Edits*>(edits)->hasChanges();
}
// ABI-INTEROP: lengthDelta
extern "C" int32_t native_icu_edits_length_delta(const void* edits) {
    return static_cast<const icu::Edits*>(edits)->lengthDelta();
}
// ABI-INTEROP: Edits::addUnchanged
extern "C" int32_t native_icu_edits_add_unchanged(void* value, int32_t length) {
    auto* edits = static_cast<icu::Edits*>(value);
    edits->addUnchanged(length);
    UErrorCode status = U_ZERO_ERROR;
    edits->copyErrorTo(status);
    return status;
}
// ABI-INTEROP: Edits::addReplace
extern "C" int32_t native_icu_edits_add_replace(void* value, int32_t oldLength, int32_t newLength) {
    auto* edits = static_cast<icu::Edits*>(value);
    edits->addReplace(oldLength, newLength);
    UErrorCode status = U_ZERO_ERROR;
    edits->copyErrorTo(status);
    return status;
}
// ABI-INTEROP: getFineIterator
extern "C" void* native_icu_edits_fine_new(const void* edits) {
    return new icu::Edits::Iterator(static_cast<const icu::Edits*>(edits)->getFineIterator());
}
// ABI-INTEROP: UMemory
extern "C" void native_icu_edits_fine_delete(void* iterator) {
    delete static_cast<icu::Edits::Iterator*>(iterator);
}
// ABI-INTEROP: findSourceIndex
extern "C" bool native_icu_edits_fine_find(void* value, int32_t index, int32_t* window, int32_t* error) {
    auto* iterator = static_cast<icu::Edits::Iterator*>(value);
    UErrorCode status = U_ZERO_ERROR;
    const bool found = iterator->findSourceIndex(index, status);
    *error = status;
    // Negative search returns false without moving the original window; all
    // getters must still report it, unlike destinationIndexFromSourceIndex.
    window[0] = iterator->sourceIndex();
    window[1] = iterator->destinationIndex();
    window[2] = iterator->oldLength();
    window[3] = iterator->newLength();
    window[4] = iterator->hasChange();
    return found;
}
// ABI-INTEROP: ucase_getSingleton
extern "C" bool native_icu_case_upper_fast(uint16_t lead, int32_t caseLocale, int32_t* delta) {
    return native_icuuc_case_upper_fast(lead, caseLocale, delta);
}
// ABI-INTEROP: ucase_getTypeOrIgnorable
extern "C" int32_t native_icu_case_type(int32_t c) { return native_icuuc_case_type(c); }
// ABI-INTEROP: ucase_toFullUpper
extern "C" int32_t native_icu_case_upper_full(int32_t c, int32_t caseLocale, void* context,
        int32_t (*iterator)(void*, int8_t),
        bool (*mapping)(void*, const uint16_t*, int32_t, int32_t, int32_t, uint8_t)) {
    return native_icuuc_case_upper_full(c, caseLocale, context, iterator, mapping);
}
// ABI-INTEROP: getLetterData
extern "C" uint32_t native_icu_greek_letter_data(int32_t c) { return native_icuuc_greek_letter_data(c); }
// ABI-INTEROP: getDiacriticData
extern "C" uint32_t native_icu_greek_diacritic_data(int32_t c) { return native_icuuc_greek_diacritic_data(c); }
// ABI-INTEROP: CaseMap::toUpper
extern "C" int32_t native_icu_case_map_upper(
        uint8_t caseLocale, const uint16_t* text, int32_t length, void* context,
        bool (*receiveText)(void*, const uint16_t*, int32_t, bool),
        bool (*receiveEdit)(void*, int32_t, int32_t, int32_t, int32_t, bool)) {
    // CaseLocale was selected by ICU4J UCaseProps from Locale.getLanguage alone.
    // NEVER pass nullptr: that would read the unrelated ICU4C global default.
    static constexpr const char* locales[] = {"", "", "tr", "lt", "el", "nl", "hy"};
    if (caseLocale >= sizeof(locales) / sizeof(locales[0])) return U_ILLEGAL_ARGUMENT_ERROR;
    UErrorCode status = U_ZERO_ERROR;
    const auto* source = reinterpret_cast<const char16_t*>(text);
    int32_t needed = icu::CaseMap::toUpper(locales[caseLocale], 0, source, length,
            nullptr, 0, nullptr, status);
    if (status != U_BUFFER_OVERFLOW_ERROR && U_FAILURE(status)) return status;
    // Original Native allocation failure remains memory failure, not IAE/IO.
    std::unique_ptr<char16_t[]> output(new (std::nothrow) char16_t[needed == 0 ? 1 : needed]);
    if (!output) return U_MEMORY_ALLOCATION_ERROR;
    icu::Edits edits;
    status = U_ZERO_ERROR;
    int32_t count = icu::CaseMap::toUpper(locales[caseLocale], 0, source, length,
            output.get(), needed, &edits, status);
    if (U_FAILURE(status)) return status;
    if (!receiveText(context, reinterpret_cast<const uint16_t*>(output.get()), count,
            edits.hasChanges())) return U_MEMORY_ALLOCATION_ERROR;
    auto iterator = edits.getFineIterator();
    while (iterator.next(status)) {
        if (!receiveEdit(context, iterator.sourceIndex(), iterator.destinationIndex(),
                iterator.oldLength(), iterator.newLength(), iterator.hasChange())) {
            return U_MEMORY_ALLOCATION_ERROR;
        }
    }
    // Both ICU Edits and native output storage are released after all synchronous
    // borrowed callbacks return, on normal/error exits. No peer escapes.
    return U_FAILURE(status) ? status : U_ZERO_ERROR;
}
#pragma GCC visibility pop
