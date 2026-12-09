// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// LocalDateTime's rules query reuses Android ICU4C, paired with the ICU4J behavior baseline.
#include <unicode/timezone.h>
#include <unicode/unistr.h>
#include <cstdint>
#include <memory>
extern "C" void* native_icu_time_zone_engine_create(const uint16_t* id, int32_t length) {
    const icu::UnicodeString name(reinterpret_cast<const UChar*>(id), length);
    std::unique_ptr<icu::TimeZone> zone(icu::TimeZone::createTimeZone(name));
    if (!zone || *zone == icu::TimeZone::getUnknown()) return nullptr;
    return zone.release();
}
extern "C" int32_t native_icu_time_zone_engine_offset(const void* handle, double millis,
                                               int32_t* seconds) {
    UErrorCode status = U_ZERO_ERROR;
    int32_t raw = 0, dst = 0;
    static_cast<const icu::TimeZone*>(handle)->getOffset(millis, false, raw, dst, status);
    if (U_FAILURE(status)) return status;
    *seconds = raw / 1000 + dst / 1000;
    return 0;
}
extern "C" void native_icu_time_zone_engine_release(void* handle) {
    delete static_cast<icu::TimeZone*>(handle);
}
