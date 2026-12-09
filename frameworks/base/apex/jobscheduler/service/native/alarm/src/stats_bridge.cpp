// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>
#include <cstdint>
#include <cstddef>
#include <vector>

// FrameworkStatsLog.write delegates to this same stats owner; there is no JNI or local sink.
extern "C" void native_alarm_log_wall_clock_time_shifted(int64_t now_rtc) {
    (void)::android::util::stats_write(::android::util::WALL_CLOCK_TIME_SHIFTED, now_rtc);
}

extern "C" void native_alarm_log_scheduled(int32_t uid, uint8_t exact, uint8_t wakeup,
        uint8_t allow_while_idle, uint8_t alarm_clock, uint8_t repeating, int32_t reason,
        uint8_t rtc, int32_t process_state) {
    (void)::android::util::stats_write(::android::util::ALARM_SCHEDULED, uid,
            exact != 0, wakeup != 0, allow_while_idle != 0, alarm_clock != 0,
            repeating != 0, reason, rtc != 0, process_state);
}

extern "C" void native_alarm_log_batch(int32_t alarms, int32_t wakeups,
        const int32_t* uids, const int32_t* counts, const int32_t* wakeup_counts, size_t size) {
    std::vector<int32_t> uidValues, countValues, wakeupValues;
    if (size != 0) {
        uidValues.assign(uids, uids + size);
        countValues.assign(counts, counts + size);
        wakeupValues.assign(wakeup_counts, wakeup_counts + size);
    }
    (void)::android::util::stats_write(::android::util::ALARM_BATCH_DELIVERED, alarms, wakeups,
            uidValues, countValues, wakeupValues);
}
