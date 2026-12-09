// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

extern "C" void native_power_notifier_interactive_stats(bool interactive) {
    using namespace android::util;
    (void)stats_write(INTERACTIVE_STATE_CHANGED, interactive
            ? INTERACTIVE_STATE_CHANGED__STATE__ON : INTERACTIVE_STATE_CHANGED__STATE__OFF);
}
extern "C" void native_power_attention_extension_stats(int64_t previous) {
    // AttentionDetector passes AtomicLong.getAndSet's long value to the original overload.
    (void)android::util::stats_write(android::util::SCREEN_TIMEOUT_EXTENSION_REPORTED, previous);
}

// ABI-INTEROP: stats_write
extern "C" void native_power_dock_state_changed(int32_t dock_state) {
    (void)android::util::stats_write(android::util::DOCK_STATE_CHANGED, dock_state);
}

// Rust/C++ language boundary for the original FrameworkStatsLog.write atoms.
// These are not Android API exports or calls between Rust owners.
// ABI-INTEROP: stats_write
extern "C" void native_power_face_down_stats(int32_t outcome, int64_t since_flip,
        int64_t saved, int64_t until_on) {
    (void)android::util::stats_write(android::util::FACE_DOWN_REPORTED,
            outcome, since_flip, saved, until_on);
}
// ABI-INTEROP: stats_write
extern "C" void native_power_undim_stats(int32_t outcome, int64_t elapsed,
        int64_t interaction) {
    (void)android::util::stats_write(android::util::TIMEOUT_AUTO_EXTENDED_REPORTED,
            outcome, elapsed, interaction);
}
