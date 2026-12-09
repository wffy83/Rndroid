// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>
#include <cstdint>

extern "C" void native_framework_stats_log_configuration(const int32_t* fields, float fontScale) {
    android::util::stats_write(android::util::RESOURCE_CONFIGURATION_CHANGED,
            fields[0], fields[1], fontScale, fields[2], fields[3], fields[4],
            fields[5], fields[6], fields[7], fields[8], fields[9], fields[10],
            fields[11], fields[12], fields[13], fields[14], fields[15]);
}
