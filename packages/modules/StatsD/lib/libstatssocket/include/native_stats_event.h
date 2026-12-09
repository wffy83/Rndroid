// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include "stats_event.h"

// Internal Native form of android.util.StatsEvent, not additional public NDK surface.
// Engine, allocation and data ownership remain in the original libstatssocket shared image.
#ifdef __cplusplus
extern "C" {
#endif
void native_stats_event_write_string(AStatsEvent* event, const uint8_t* utf8, size_t length);
// Same encoder, with StatsEvent.Builder's signed-byte node counts and length-delimited tags.
void native_stats_event_write_attribution_chain(AStatsEvent* event, const int32_t* uids,
        int32_t uid_count, const uint8_t* const* tags, const size_t* tag_lengths,
        int32_t tag_count);
// Builds once with StatsEvent.Builder's timestamp validation. Buffer is borrowed until release.
const uint8_t* native_stats_event_build(AStatsEvent* event, size_t* length, bool pooled);
#ifdef __cplusplus
}
#endif
