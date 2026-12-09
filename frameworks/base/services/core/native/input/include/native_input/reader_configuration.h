/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Borrowed only for the duration of native_input_apply_reader_configuration. UTF-16 is
// deliberate: the original JNI callback passes GetStringUTFChars to inputflinger, including
// Java's modified UTF-8 encoding of NUL and supplementary characters.
struct NativeInputUtf16 {
    const uint16_t* data;
    size_t length;
};

struct NativeInputStringPair {
    struct NativeInputUtf16 key;
    struct NativeInputUtf16 value;
};

struct NativeInputReaderValues {
    uint8_t has_virtual_key_quiet_time;
    int32_t virtual_key_quiet_time_millis;
    const struct NativeInputUtf16* excluded_names;
    size_t excluded_name_count;
    const struct NativeInputStringPair* ports;
    size_t port_count;
    const struct NativeInputStringPair* unique_ids;
    size_t unique_id_count;
    const struct NativeInputStringPair* device_types;
    size_t device_type_count;
    const struct NativeInputStringPair* keyboard_layouts;
    size_t keyboard_layout_count;
    uint8_t has_pointer_gesture_timing;
    int32_t hover_tap_timeout_millis;
    int32_t double_tap_timeout_millis;
    int32_t long_press_timeout_millis;
    uint8_t has_hover_tap_slop;
    int32_t hover_tap_slop;
};

// The first argument is the caller-owned android::InputReaderConfiguration*. The last is the
// one C++ NativeInputManager policy state's address. Java-side getter fields are applied first,
// followed by the original mLock-protected policy snapshot before returning to InputReader.
void native_input_apply_reader_configuration(void* configuration,
                                             const struct NativeInputReaderValues* values,
                                             void* policy_state);

// Same policy owner, separate original getDispatcherConfiguration callback. Each getter may
// fail independently, leaving only that field at the inputflinger constructor default.
void native_input_apply_dispatcher_configuration(void* configuration,
                                                 uint8_t has_key_repeat_timeout,
                                                 int32_t key_repeat_timeout_millis,
                                                 uint8_t has_key_repeat_delay,
                                                 int32_t key_repeat_delay_millis);

#ifdef __cplusplus
}
#endif
