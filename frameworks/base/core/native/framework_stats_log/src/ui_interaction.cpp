// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cstdint>
#include <statslog.h>

// ABI-INTEROP: stats_write
extern "C" void native_framework_stats_log_ui_interaction_frame_info(
        int32_t interaction, int64_t total, int64_t missed, int64_t maxFrameTimeNanos,
        int64_t sfMissed, int64_t appMissed, int64_t maxSuccessiveMissed, int32_t resolution) {
    (void)android::util::stats_write(android::util::UI_INTERACTION_FRAME_INFO_REPORTED,
            interaction, total, missed, maxFrameTimeNanos, sfMissed, appMissed,
            maxSuccessiveMissed, resolution);
}
