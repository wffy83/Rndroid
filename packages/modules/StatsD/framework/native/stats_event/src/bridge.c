// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <native_stats_event.h>

void native_stats_event_write_string_bridge(AStatsEvent* event, const uint8_t* value, size_t length) {
    native_stats_event_write_string(event, value, length);
}
// ABI-INTEROP: AStatsEvent_writeAttributionChain
void native_stats_event_write_attribution_chain_bridge(AStatsEvent* event, const int32_t* uids,
        int32_t uid_count, const uint8_t* const* tags, const size_t* tag_lengths,
        int32_t tag_count) {
    native_stats_event_write_attribution_chain(event, uids, uid_count, tags, tag_lengths, tag_count);
}
const uint8_t* native_stats_event_build_bridge(AStatsEvent* event, size_t* length, bool pooled) {
    return native_stats_event_build(event, length, pooled);
}
