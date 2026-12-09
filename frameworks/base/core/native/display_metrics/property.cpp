// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/properties.h>
#include <cstdint>

// ABI-INTEROP: SystemProperties_get_integral
extern "C" int32_t native_display_metrics_read_density() {
    // Same SystemProperties.getInt behavior as DisplayMetrics.getDeviceDensity, including
    // the emulator override and libbase's original integer parser/default handling.
    return android::base::GetIntProperty<int32_t>("qemu.sf.lcd_density",
            android::base::GetIntProperty<int32_t>("ro.sf.lcd_density", 160));
}
