// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original FrameworkStatsLog VIBRATOR_STATE_CHANGED schema and shared libstatslog transport.
// This bridge has no queue, cache, scheduling policy or battery-statistics state.
#include <statslog.h>
#include <cstddef>
#include <vector>

extern "C" void native_vibrator_stats_write_state(int32_t uid, bool on, int64_t duration) {
    using namespace android::util;
    (void)stats_write_non_chained(VIBRATOR_STATE_CHANGED, uid, nullptr,
            on ? VIBRATOR_STATE_CHANGED__STATE__ON : VIBRATOR_STATE_CHANGED__STATE__OFF,
            duration);
}

struct NativeVibrationReportFields {
    int32_t uid, vibration_type, usage, status;
    bool ended_by_same_uid;
    int32_t ended_by_usage, interrupted_usage, repeat_count;
    int32_t total_duration, on_duration, start_latency, end_latency;
    int32_t compose_count, pwle_count, on_count, off_count, perform_count;
    int32_t amplitude_count, external_count, composition_size, pwle_size;
};
struct NativeVibrationIntArray { const int32_t* data; size_t length; };
static std::vector<int32_t> copyArray(NativeVibrationIntArray array) {
    // Generated FrameworkStatsLog normalizes null arrays to empty before StatsEvent.
    // The matching generated C++ writer encodes the same count zero; avoid null arithmetic.
    return array.length == 0 ? std::vector<int32_t>{}
                            : std::vector<int32_t>(array.data, array.data + array.length);
}
extern "C" void native_vibrator_stats_write_report(const NativeVibrationReportFields* fields,
        NativeVibrationIntArray supportedPrimitives, NativeVibrationIntArray supportedEffects,
        NativeVibrationIntArray unsupportedPrimitives, NativeVibrationIntArray unsupportedEffects) {
    using namespace android::util;
    const auto& f = *fields;
    (void)stats_write_non_chained(VIBRATION_REPORTED, f.uid, nullptr,
            f.vibration_type, f.usage, f.status, f.ended_by_same_uid, f.ended_by_usage,
            f.interrupted_usage, f.repeat_count, f.total_duration, f.on_duration,
            f.start_latency, f.end_latency, f.compose_count, f.pwle_count, f.on_count,
            f.off_count, f.perform_count, f.amplitude_count, f.external_count,
            copyArray(supportedPrimitives), copyArray(supportedEffects),
            copyArray(unsupportedPrimitives), copyArray(unsupportedEffects),
            f.composition_size, f.pwle_size);
}
