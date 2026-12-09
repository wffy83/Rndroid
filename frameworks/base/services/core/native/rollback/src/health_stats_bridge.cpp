// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <cstdint>

extern "C" void native_rollback_write_watchdog_event(int32_t rollbackType, const char* packageName,
                                                     int32_t packageVersionCode,
                                                     int32_t rollbackReason,
                                                     const char* failingPackageName) {
    const ::android::util::BytesField experimentIds(nullptr, 0);
    (void)::android::util::stats_write(::android::util::WATCHDOG_ROLLBACK_OCCURRED, rollbackType,
                                       packageName, packageVersionCode, rollbackReason,
                                       failingPackageName, experimentIds);
}
