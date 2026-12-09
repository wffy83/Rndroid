// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original display-owner Trace calls over the existing process-shared libcutils tracing.
// No trace configuration, buffer, logger, thread or state is owned by this bridge.
#include <cutils/trace.h>
extern "C" bool native_display_power_trace_enabled() { return atrace_is_tag_enabled(ATRACE_TAG_POWER); }
extern "C" void native_display_power_trace_begin(const char* name) { atrace_begin(ATRACE_TAG_POWER, name); }
extern "C" void native_display_power_trace_end() { atrace_end(ATRACE_TAG_POWER); }
extern "C" void native_display_power_trace_counter(const char* name, int32_t value) { atrace_int(ATRACE_TAG_POWER, name, value); }
extern "C" void native_display_power_trace_track_begin(const char* track, const char* name, int32_t cookie) {
    atrace_async_for_track_begin(ATRACE_TAG_POWER, track, name, cookie);
}
extern "C" void native_display_power_trace_track_end(const char* track, int32_t cookie) {
    atrace_async_for_track_end(ATRACE_TAG_POWER, track, cookie);
}
