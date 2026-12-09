// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <unicode/fieldpos.h>
#include <unicode/locid.h>
#include <unicode/smpdtfmt.h>
#include <unicode/stringpiece.h>
#include <unicode/timezone.h>
#include <unicode/unistr.h>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>

using Receive = bool (*)(void*, int32_t, const uint8_t*, size_t);

extern "C" int32_t native_simple_date_format_numeric_format(
        int32_t pattern_kind, const uint8_t* locale, size_t locale_len,
        const uint8_t* zone, size_t zone_len, const int64_t* times, size_t count,
        void* context, Receive receive) {
    if (locale == nullptr || zone == nullptr || times == nullptr || receive == nullptr ||
            count == 0 || count > 2 || (pattern_kind != 0 && pattern_kind != 1 &&
                    pattern_kind != 2 && pattern_kind != 3)) return 1;
    UErrorCode status = U_ZERO_ERROR;
    const auto selected = icu::Locale::forLanguageTag(
            icu::StringPiece(reinterpret_cast<const char*>(locale),
                    static_cast<int32_t>(locale_len)), status);
    if (U_FAILURE(status)) return static_cast<int32_t>(status);
    const char* selected_pattern = pattern_kind == 0 ? "yyyy-MM-dd HH:mm:ss.SSS"
            : pattern_kind == 1 ? "yyyy-MM-dd-HH-mm-ss-SSS"
            : pattern_kind == 2 ? "yyyy-MM-dd" : "yyyy-MM-dd HH:mm:ss.SSS z";
    const icu::UnicodeString pattern = icu::UnicodeString::fromUTF8(selected_pattern);
    icu::SimpleDateFormat format(pattern, selected, status);
    if (U_FAILURE(status)) return static_cast<int32_t>(status);
    const icu::UnicodeString zone_id = icu::UnicodeString::fromUTF8(
            icu::StringPiece(reinterpret_cast<const char*>(zone),
                    static_cast<int32_t>(zone_len)));
    std::unique_ptr<icu::TimeZone> selected_zone(icu::TimeZone::createTimeZone(zone_id));
    if (!selected_zone || *selected_zone == icu::TimeZone::getUnknown()) return 2;
    format.adoptTimeZone(selected_zone.release());
    for (int32_t index = 0; index < static_cast<int32_t>(count); ++index) {
        icu::UnicodeString formatted;
        icu::FieldPosition field(0);
        format.format(static_cast<UDate>(times[index]), formatted, field);
        std::string text;
        formatted.toUTF8String(text);
        if (!receive(context, index, reinterpret_cast<const uint8_t*>(text.data()), text.size())) {
            return 3;
        }
    }
    return 0;
}
