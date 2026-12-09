// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>
#include <cstdint>

extern "C" void native_sensor_privacy_toggle_stats(int32_t source, int32_t sensor,
        bool enabled, int64_t minutes, bool shutdown) {
    using namespace android::util;
    const int32_t logSensor = sensor == 1 ? PRIVACY_SENSOR_TOGGLE_INTERACTION__SENSOR__MICROPHONE
        : sensor == 2 ? PRIVACY_SENSOR_TOGGLE_INTERACTION__SENSOR__CAMERA
        : PRIVACY_SENSOR_TOGGLE_INTERACTION__SENSOR__SENSOR_UNKNOWN;
    const int32_t action = shutdown ? PRIVACY_SENSOR_TOGGLE_INTERACTION__ACTION__ACTION_UNKNOWN
        : enabled ? PRIVACY_SENSOR_TOGGLE_INTERACTION__ACTION__TOGGLE_OFF
        : PRIVACY_SENSOR_TOGGLE_INTERACTION__ACTION__TOGGLE_ON;
    // SensorPrivacyToggleSourceProto values differ from this atom's Source enum.
    const int32_t logSource = source == 1 ? PRIVACY_SENSOR_TOGGLE_INTERACTION__SOURCE__QS_TILE
        : source == 2 ? PRIVACY_SENSOR_TOGGLE_INTERACTION__SOURCE__SETTINGS
        : source == 3 ? PRIVACY_SENSOR_TOGGLE_INTERACTION__SOURCE__DIALOG
        : PRIVACY_SENSOR_TOGGLE_INTERACTION__SOURCE__SOURCE_UNKNOWN;
    (void)stats_write(PRIVACY_SENSOR_TOGGLE_INTERACTION, logSensor, action, logSource, minutes);
}
