/* SPDX-License-Identifier: Apache-2.0 */
#include <unicode/locid.h>
#include <unicode/utypes.h>
#include <unicode/unistr.h>

#include <cstddef>
#include <cstdint>
#include <string>

// The original LocaleNative.setDefaultNative converts the BCP-47 tag to one ICU4C Locale,
// then mutates ICU4C's own process default. No libcore Locale/LocaleList state lives here.
extern "C" int32_t native_locale_apply_icu_default(const char* tag, size_t length) {
    if (tag == nullptr) return U_ILLEGAL_ARGUMENT_ERROR;
    UErrorCode status = U_ZERO_ERROR;
    const std::string language_tag(tag, length);
    icu::Locale locale = icu::Locale::forLanguageTag(language_tag.c_str(), status);
    if (U_FAILURE(status)) return static_cast<int32_t>(status);
    if (locale.isBogus()) return U_ILLEGAL_ARGUMENT_ERROR;
    icu::Locale::setDefault(locale, status);
    return U_FAILURE(status) ? static_cast<int32_t>(status) : 0;
}

using TextReceiver = bool (*)(void*, const uint16_t*, size_t);

// The original Locale normalizers call String root case conversion before
// validating ASCII subtags. Use the paired ICU engine for non-ASCII expansions,
// rather than silently treating an invalid raw field as an invalid folded field.
// ABI-INTEROP: CaseMapperNative_toLowerCase, CaseMapperNative_toUpperCase
extern "C" int32_t native_locale_root_case(const uint16_t* input, size_t length,
                                         bool upper, TextReceiver receive, void* context) {
    icu::UnicodeString text(false, reinterpret_cast<const UChar*>(input),
                            static_cast<int32_t>(length));
    if (upper) text.toUpper(icu::Locale::getRoot());
    else text.toLower(icu::Locale::getRoot());
    if (text.isBogus()) return 2;  // Original result allocation failure.
    return receive(context, reinterpret_cast<const uint16_t*>(text.getBuffer()),
                   static_cast<size_t>(text.length())) ? 0 : 2;
}

// Same two ScopedIcuLocale conversions and same component algorithms as the
// original four JNI peers. Invalid ICU tags return null; they do not consult
// or mutate ICU's independent process default.
// ABI-INTEROP: LocaleNative_getDisplayLanguageNative, LocaleNative_getDisplayScriptNative, LocaleNative_getDisplayCountryNative, LocaleNative_getDisplayVariantNative
extern "C" int32_t native_locale_display_component(
        const char* target_tag, size_t target_length,
        const char* display_tag, size_t display_length, uint8_t component,
        TextReceiver receive, void* context) {
    UErrorCode status = U_ZERO_ERROR;
    const std::string display_text(display_tag, display_length);
    const icu::Locale display = icu::Locale::forLanguageTag(display_text.c_str(), status);
    if (U_FAILURE(status) || display.isBogus()) return 1;
    status = U_ZERO_ERROR;
    const std::string target_text(target_tag, target_length);
    const icu::Locale target = icu::Locale::forLanguageTag(target_text.c_str(), status);
    if (U_FAILURE(status) || target.isBogus()) return 1;
    icu::UnicodeString text;
    switch (component) {
        case 0: target.getDisplayLanguage(display, text); break;
        case 1: target.getDisplayScript(display, text); break;
        case 2: target.getDisplayCountry(display, text); break;
        case 3: target.getDisplayVariant(display, text); break;
        default: return 1;
    }
    if (text.isBogus()) return 2;
    return receive(context, reinterpret_cast<const uint16_t*>(text.getBuffer()),
                   static_cast<size_t>(text.length())) ? 0 : 2;
}
