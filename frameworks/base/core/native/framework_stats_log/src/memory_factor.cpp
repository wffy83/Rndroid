// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <cstdint>
#include <statslog.h>

extern "C" void native_framework_stats_log_memory_factor_state_changed(int32_t factor) {
    // Match the generated Java write(int,int): its int field carries the exclusive-state
    // annotation. AppProfiler passes its memFactor unchanged, despite the proto enum labels.
    // The void Framework API does not propagate stats socket write errors to AppProfiler.
    (void)android::util::stats_write(android::util::MEMORY_FACTOR_STATE_CHANGED, factor);
}
