// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <cstddef>
#include <cstdint>

// Data-only replacement of the original EventLogHelper JNI language arguments.
struct NativeEventLogItem {
    int32_t kind;
    int64_t number;
    float fractional;
    const uint8_t* text;
    size_t text_length;
};
struct NativeEventLogReadResult {
    // 0: normal end/EAGAIN; 1: errno; 2: original "Event too short"; 3: receiver failed.
    int32_t kind;
    int32_t error;
};
using NativeEventLogReceive = int32_t (*)(void*, const uint8_t*, size_t);
extern "C" {
int32_t native_event_log_write_int32(int32_t tag, int32_t value);
int32_t native_event_log_write_int64(int32_t tag, int64_t value);
int32_t native_event_log_write_float32(int32_t tag, float value);
int32_t native_event_log_write_string(int32_t tag, const uint8_t* bytes, size_t length,
                                    bool present);
int32_t native_event_log_write_array(int32_t tag, size_t count, bool null_array, void* context,
        void (*next)(void*, size_t, NativeEventLogItem*));
NativeEventLogReadResult native_event_log_read(const int32_t* tags, size_t count,
                                             int64_t timestamp, bool wrapping,
                                             void* context, NativeEventLogReceive receive);
}
