// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <memory>
#include <cstdio>
#include <cstring>
#include <unicode/datefmt.h>
#include <unicode/dtptngen.h>
#include <unicode/locid.h>
#include <unicode/region.h>
#include <unicode/smpdtfmt.h>
#include <unicode/ures.h>

using Receiver = bool (*)(void*, const uint16_t*, int32_t);

namespace {
using Resource = std::unique_ptr<UResourceBundle, decltype(&ures_close)>;

// The generator supplies all pattern matching and resource/decimal initialization.
// Its public API has no per-instance hour-policy setter. Only the selected single-j
// skeletons need the original requested locale's preferred hour, not allowed C/J data.
UChar preferred_for_region(UResourceBundle* time_data, const char* language,
        const char* country, bool& found, UErrorCode& status) {
    char key[ULOC_LANG_CAPACITY + ULOC_COUNTRY_CAPACITY + 2];
    const int length = std::snprintf(key, sizeof(key), "%s_%s", language, country);
    if (length < 0 || static_cast<size_t>(length) >= sizeof(key)) {
        status = U_INVALID_FORMAT_ERROR;
        return 0;
    }
    Resource entry(ures_getByKey(time_data, key, nullptr, &status), ures_close);
    if (status == U_MISSING_RESOURCE_ERROR) {
        status = U_ZERO_ERROR;
        entry.reset(ures_getByKey(time_data, country, nullptr, &status));
    }
    if (status == U_MISSING_RESOURCE_ERROR) {
        status = U_ZERO_ERROR;
        found = false;
        return 0;
    }
    if (U_FAILURE(status)) return 0;
    found = true;
    int32_t count = 0;
    const UChar* preferred = ures_getStringByKey(entry.get(), "preferred", &count, &status);
    if (U_SUCCESS(status)) {
        if (count == 0) status = U_INVALID_FORMAT_ERROR;
        return count == 0 ? 0 : preferred[0];
    }
    if (status != U_MISSING_RESOURCE_ERROR) return 0;
    status = U_ZERO_ERROR;
    Resource allowed(ures_getByKey(entry.get(), "allowed", nullptr, &status), ures_close);
    if (status == U_MISSING_RESOURCE_ERROR) {
        status = U_ZERO_ERROR;
        return u'H';
    }
    if (U_FAILURE(status)) return 0;
    if (ures_getType(allowed.get()) == URES_ARRAY) {
        if (ures_getSize(allowed.get()) == 0) return u'H';
        preferred = ures_getStringByIndex(allowed.get(), 0, &count, &status);
    } else {
        preferred = ures_getString(allowed.get(), &count, &status);
    }
    if (U_FAILURE(status)) return 0;
    if (count == 0) status = U_INVALID_FORMAT_ERROR;
    return count == 0 ? 0 : preferred[0];
}

UChar requested_hour(const icu::Locale& requested, UErrorCode& status) {
    const char* language = requested.getLanguage();
    const char* country = requested.getCountry();
    icu::Locale maximized(icu::Locale::getRoot());
    // Android 14 ICU4J applies likely subtags BEFORE rg (ICU4C's order differs).
    if (*language == '\0' || *country == '\0') {
        maximized = requested;
        maximized.addLikelySubtags(status);
        if (U_FAILURE(status)) return 0;
        language = maximized.getLanguage();
        country = maximized.getCountry();
    }
    char region_override[3] = {};
    UErrorCode keyword_status = U_ZERO_ERROR;
    const int32_t region_length = requested.getKeywordValue(
            "rg", region_override, sizeof(region_override), keyword_status);
    // The original reads only the first two characters even for a longer subdivision.
    if (keyword_status == U_BUFFER_OVERFLOW_ERROR) keyword_status = U_ZERO_ERROR;
    if (U_FAILURE(keyword_status)) { status = keyword_status; return 0; }
    if (region_length > 0) {
        region_override[region_length > 2 ? 2 : region_length] = '\0';
        country = region_override;
    }
    if (*language == '\0') language = "und";
    if (*country == '\0') country = "001";
    Resource supplemental(ures_openDirect(nullptr, "supplementalData", &status), ures_close);
    if (U_FAILURE(status)) return 0;
    Resource time_data(ures_getByKey(supplemental.get(), "timeData", nullptr, &status), ures_close);
    if (U_FAILURE(status)) return 0;
    bool found = false;
    UChar preferred = preferred_for_region(time_data.get(), language, country, found, status);
    if (U_FAILURE(status)) return 0;
    char hour_cycle[4] = {};
    keyword_status = U_ZERO_ERROR;
    const int32_t hour_length = requested.getKeywordValue(
            "hours", hour_cycle, sizeof(hour_cycle), keyword_status);
    // Longer or unrecognized values are not an override, as in the original switch.
    if (keyword_status == U_BUFFER_OVERFLOW_ERROR) keyword_status = U_ZERO_ERROR;
    if (U_FAILURE(keyword_status)) { status = keyword_status; return 0; }
    UChar explicit_hour = 0;
    if (hour_length == 3) {
        if (std::strcmp(hour_cycle, "h24") == 0) explicit_hour = u'k';
        else if (std::strcmp(hour_cycle, "h23") == 0) explicit_hour = u'H';
        else if (std::strcmp(hour_cycle, "h12") == 0) explicit_hour = u'h';
        else if (std::strcmp(hour_cycle, "h11") == 0) explicit_hour = u'K';
    }
    if (!found) {
        UErrorCode region_status = U_ZERO_ERROR;
        const icu::Region* region = icu::Region::getInstance(country, region_status);
        if (U_SUCCESS(region_status) && region != nullptr) {
            preferred = preferred_for_region(time_data.get(), language,
                    region->getRegionCode(), found, status);
        } else if (region_status != U_ILLEGAL_ARGUMENT_ERROR) {
            // Only the original IllegalArgumentException catch is a graceful miss.
            status = U_FAILURE(region_status) ? region_status : U_INTERNAL_PROGRAM_ERROR;
        }
        if (U_FAILURE(status)) return 0;
    }
    return explicit_hour != 0 ? explicit_hour : found ? preferred : u'H';
}
}  // namespace

extern "C" int32_t native_icu_date_pattern_engine_best(
        const char* locale, const char* resource_locale, const uint16_t* skeleton, int32_t length,
        void (*before_best)(), bool skip_standard, void* context, Receiver receive) {
    UErrorCode status = U_ZERO_ERROR;
    const icu::Locale resource = icu::Locale::createFromName(
            resource_locale == nullptr ? locale : resource_locale);
    std::unique_ptr<icu::DateTimePatternGenerator> generator(
            skip_standard
                    ? icu::DateTimePatternGenerator::createInstanceNoStdPat(
                              resource, status)
                    : icu::DateTimePatternGenerator::createInstance(
                              resource, status));
    if (U_FAILURE(status)) return status;
    if (!generator) return U_MEMORY_ALLOCATION_ERROR;
    // Original resource/decimal initialization failures precede hour-policy failures.
    UChar hour = 0;
    if (resource_locale != nullptr) {
        hour = requested_hour(icu::Locale::createFromName(locale), status);
    }
    if (U_FAILURE(status)) return status;
    // DateFormat's CompatChanges query occurs after getInstance, before getBestPattern.
    if (before_best) before_best();
    icu::UnicodeString request(reinterpret_cast<const UChar*>(skeleton), length);
    const bool single_j = resource_locale != nullptr && length > 0
            && request.charAt(0) == u'j' && (length == 1 || request.charAt(1) != u'j');
    if (single_j) {
        // The selected Calendar four skeletons contain one leading j. This is exactly
        // its hourLen=1/dayPeriodLen=1 projection before shared ICU4C pattern matching.
        request.replace(0, 1, hour);
        if (hour == u'h' || hour == u'K') request.insert(0, u'a');
    }
    if (request.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
    icu::UnicodeString pattern = generator->getBestPattern(request, status);
    if (U_FAILURE(status)) return status;
    if (pattern.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
    if (single_j) {
        // ICU4C's final h/K and H/k adjustment otherwise uses the resource locale's
        // preference. Preserve the requested default-hour character only in this j path.
        bool quoted = false;
        for (int32_t index = 0; index < pattern.length(); ++index) {
            const UChar unit = pattern.charAt(index);
            if (unit == u'\'') quoted = !quoted;
            else if (!quoted && (unit == u'h' || unit == u'H' || unit == u'K' || unit == u'k')) {
                pattern.setCharAt(index, hour);
            }
        }
        if (pattern.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
    }
    return receive(context, reinterpret_cast<const uint16_t*>(pattern.getBuffer()),
            pattern.length()) ? U_ZERO_ERROR : U_MEMORY_ALLOCATION_ERROR;
}

// libcore's SimpleDateFormatData obtains the LONG time pattern for a Gregorian calendar.
// DateFormat's 24-hour-locale heuristic observes this pattern, not the ICU4C default locale.
extern "C" int32_t native_icu_date_pattern_engine_long_time(
        const char* locale, void* context, Receiver receive) {
    UErrorCode status = U_ZERO_ERROR;
    icu::Locale selected = icu::Locale::createFromName(locale);
    selected.setKeywordValue("calendar", "gregorian", status);
    if (U_FAILURE(status)) return status;
    std::unique_ptr<icu::DateFormat> format(
            icu::DateFormat::createTimeInstance(icu::DateFormat::kLong, selected));
    if (!format) return U_MEMORY_ALLOCATION_ERROR;
    if (format->getDynamicClassID() != icu::SimpleDateFormat::getStaticClassID()) {
        return U_INTERNAL_PROGRAM_ERROR;
    }
    const auto* simple = static_cast<const icu::SimpleDateFormat*>(format.get());
    icu::UnicodeString pattern;
    simple->toPattern(pattern);
    if (pattern.isBogus()) return U_MEMORY_ALLOCATION_ERROR;
    return receive(context, reinterpret_cast<const uint16_t*>(pattern.getBuffer()),
            pattern.length()) ? U_ZERO_ERROR : U_MEMORY_ALLOCATION_ERROR;
}
