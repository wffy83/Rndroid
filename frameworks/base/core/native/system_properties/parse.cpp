// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// SystemProperties_get_integral uses this same mature libbase parser, including hexadecimal,
// whitespace, overflow and default-value behavior. No property storage is owned here.
#include <android-base/parseint.h>
#include <android-base/parsebool.h>
#include <android-base/properties.h>
#include <stdint.h>

// ABI-INTEROP: SystemProperties_get_boolean
extern "C" bool native_system_properties_get_boolean(const char* key, bool fallback) {
    // Same property service / ParseBool as SystemProperties_get_boolean, without a UTF-8
    // decoding precondition on the property's bytes. Unknown values use the supplied default.
    return android::base::GetBoolProperty(key, fallback);
}

// ABI-INTEROP: SystemProperties_get_integral
extern "C" int32_t native_system_properties_parse_int(const char* value, int32_t fallback) {
    int32_t result = fallback;
    android::base::ParseInt<int32_t>(value, &result);
    return result;
}

// ABI-INTEROP: SystemProperties_get_integral
extern "C" int64_t native_system_properties_parse_long(const char* value, int64_t fallback) {
    int64_t result = fallback;
    android::base::ParseInt<int64_t>(value, &result);
    return result;
}

// ABI-INTEROP: SystemProperties_get_booleanH
extern "C" bool native_system_properties_parse_bool(const char* value, bool fallback) {
    switch (android::base::ParseBool(value)) {
        case android::base::ParseBoolResult::kFalse: return false;
        case android::base::ParseBoolResult::kTrue: return true;
        case android::base::ParseBoolResult::kError: return fallback;
    }
    return fallback;
}
