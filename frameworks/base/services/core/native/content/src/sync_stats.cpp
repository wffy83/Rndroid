// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cstdint>
#include <statslog.h>

extern "C" void native_content_sync_exemption_stats(int32_t uid, int32_t state,
        bool active, int32_t restriction) {
    (void)android::util::stats_write(android::util::SYNC_EXEMPTION_OCCURRED,
            uid, state, active, restriction);
}
