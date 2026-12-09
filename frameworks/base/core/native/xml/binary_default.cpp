// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// android.util.Xml.ENABLE_BINARY_DEFAULT: one immutable property snapshot per process.
// No parser, stream, or service state is copied into consumers of this shared image.
#include <android-base/properties.h>
extern "C" bool native_xml_binary_default() {
    static const bool value = android::base::GetBoolProperty("persist.sys.binary_xml", true);
    return value;
}
