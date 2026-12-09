// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cstdint>
#include <statslog.h>

extern "C" void native_framework_stats_log_device_wide_job_constraint_changed(
        int32_t proto_constraint, int32_t satisfied) {
    // FrameworkStatsLog.write(int,int,int) is void: the original Job caller does not receive
    // a transport failure from StatsLog. Keep the generated atom schema and shared writer.
    (void)android::util::stats_write(
            android::util::DEVICE_WIDE_JOB_CONSTRAINT_CHANGED, proto_constraint,
            satisfied != 0
                    ? android::util::DEVICE_WIDE_JOB_CONSTRAINT_CHANGED__STATE__SATISFIED
                    : android::util::DEVICE_WIDE_JOB_CONSTRAINT_CHANGED__STATE__UNSATISFIED);
}
