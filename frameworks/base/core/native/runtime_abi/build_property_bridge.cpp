// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Build's fixed SystemProperties.getInt input uses the original mature native parser.
#include <android-base/properties.h>

extern "C" bool native_build_is_debuggable_property() {
    return android::base::GetIntProperty<int32_t>("ro.debuggable", 0) == 1;
}
