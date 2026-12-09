// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/* Android 14 ConnectivityStatsLog atom 650, using the retained native statsd writer. */
#include <stats_event.h>

#include <cstddef>
#include <cstdint>
#include <cstdlib>

extern "C" void native_connectivity_daily_keepalive_stats_write(
        const uint8_t* durations, size_t durations_len, const uint8_t* lifetimes,
        size_t lifetimes_len, int32_t requests, int32_t automatic_requests,
        int32_t distinct_uids, const int32_t* uids, size_t uid_count) {
    constexpr uint32_t kDailyKeepaliveInfoReported = 650;
    constexpr uint8_t kEmpty = 0;
    AStatsEvent* event = AStatsEvent_obtain();
    if (event == nullptr) std::abort();
    AStatsEvent_setAtomId(event, kDailyKeepaliveInfoReported);
    AStatsEvent_writeByteArray(event, durations_len == 0 ? &kEmpty : durations, durations_len);
    AStatsEvent_writeByteArray(event, lifetimes_len == 0 ? &kEmpty : lifetimes, lifetimes_len);
    AStatsEvent_writeInt32(event, requests);
    AStatsEvent_writeInt32(event, automatic_requests);
    AStatsEvent_writeInt32(event, distinct_uids);
    AStatsEvent_writeInt32Array(event, uids, uid_count);
    (void)AStatsEvent_write(event);
    AStatsEvent_release(event);
}
