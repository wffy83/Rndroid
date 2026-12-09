// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cutils/trace.h>
#include <statslog.h>
#include <cstdint>

// DeviceStateManagerService.commitPendingState's original stats and system-server trace.
extern "C" void native_device_state_commit_observability(int32_t state, bool first,
        const char* trace_name) {
    (void)android::util::stats_write(android::util::DEVICE_STATE_CHANGED, state, first);
    atrace_instant_for_track(ATRACE_TAG_SYSTEM_SERVER, "DeviceStateChanged", trace_name);
}
