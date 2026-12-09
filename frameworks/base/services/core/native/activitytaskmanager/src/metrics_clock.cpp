// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// ActivityMetricsLogger's SystemClock calls stay on the original libutils clocks.
#include <cstdint>
#include <utils/SystemClock.h>

extern "C" int64_t native_atms_metrics_uptime_nanos() {
    return android::uptimeNanos();
}

extern "C" int64_t native_atms_metrics_elapsed_realtime_nanos() {
    return android::elapsedRealtimeNano();
}
