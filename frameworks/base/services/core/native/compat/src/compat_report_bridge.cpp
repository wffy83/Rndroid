// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <cstdint>

extern "C" void native_platform_compat_write_report(int32_t uid, int64_t changeId,
                                                     int32_t state, int32_t source) {
    (void)::android::util::stats_write(
            ::android::util::APP_COMPATIBILITY_CHANGE_REPORTED, uid, changeId, state, source);
}
