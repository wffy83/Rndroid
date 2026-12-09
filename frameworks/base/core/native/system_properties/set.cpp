// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/properties.h>
#if defined(__BIONIC__)
#include <sys/system_properties.h>
#endif

// Same native_set primitive as android_os_SystemProperties.cpp. No storage or JNI forwarding.
// ABI-INTEROP: SystemProperties_set
extern "C" bool native_system_properties_write(const char* key, const char* value) {
#if defined(__BIONIC__)
    return __system_property_set(key, value) == 0;
#else
    return android::base::SetProperty(key, value);
#endif
}
