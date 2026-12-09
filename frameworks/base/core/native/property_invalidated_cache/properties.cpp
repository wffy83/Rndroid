// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/parseint.h>
#include <android-base/properties.h>
#include <stdint.h>
#if defined(__BIONIC__)
#include <sys/system_properties.h>
#endif

// SystemProperties.Handle.getLong and SystemProperties.getLong share libbase's parser.
// ABI-INTEROP: __system_property_read_callback, android::base::ParseInt
extern "C" int64_t native_property_cache_read(const char* name, const void** handle) {
#if defined(__BIONIC__)
    if (*handle == nullptr) *handle = __system_property_find(name);
    if (*handle == nullptr) return 0;
    int64_t value = 0;
    __system_property_read_callback(static_cast<const prop_info*>(*handle),
        [](void* cookie, const char*, const char* text, uint32_t) {
            android::base::ParseInt(text, static_cast<int64_t*>(cookie));
        }, &value);
    return value;
#else
    (void)handle;
    return android::base::GetIntProperty<int64_t>(name, 0);
#endif
}
