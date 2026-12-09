// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

extern "C" void native_battery_stats_screen_brightness(int32_t brightness) {
    (void)android::util::stats_write(android::util::SCREEN_BRIGHTNESS_CHANGED, brightness);
}
