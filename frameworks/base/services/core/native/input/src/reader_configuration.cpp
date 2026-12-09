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

#define LOG_TAG "InputManager-JNI"

#include <InputDispatcherConfiguration.h>
#include <InputReaderBase.h>
#include <android-base/parseint.h>
#include <native_input/policy_state.h>
#include <native_input/reader_configuration.h>
#include <utils/Log.h>
#include <utils/Timers.h>

#include <algorithm>
#include <string>
#include <utility>

namespace {

// ScopedUtfChars/GetStringUTFChars in the original JNI policy returns modified UTF-8.
// Keep this conversion at the C++ boundary so Rust does not re-encode reader strings
// differently from the existing inputflinger consumer.
std::string toModifiedUtf8(const NativeInputUtf16& input) {
    std::string result;
    result.reserve(input.length * 3);
    for (size_t i = 0; i < input.length; ++i) {
        const uint16_t unit = input.data[i];
        if (unit != 0 && unit < 0x80) {
            result.push_back(static_cast<char>(unit));
        } else if (unit < 0x800) {
            result.push_back(static_cast<char>(0xc0 | (unit >> 6)));
            result.push_back(static_cast<char>(0x80 | (unit & 0x3f)));
        } else {
            result.push_back(static_cast<char>(0xe0 | (unit >> 12)));
            result.push_back(static_cast<char>(0x80 | ((unit >> 6) & 0x3f)));
            result.push_back(static_cast<char>(0x80 | (unit & 0x3f)));
        }
    }
    return result;
}

} // namespace

extern "C" void native_input_apply_reader_configuration(void* configuration,
                                                        const NativeInputReaderValues* values,
                                                        void* policy_state) {
    auto* config = static_cast<android::InputReaderConfiguration*>(configuration);
    auto* policy = static_cast<android::NativeInputPolicyState*>(policy_state);
    LOG_ALWAYS_FATAL_IF(config == nullptr || values == nullptr || policy == nullptr,
                        "InputReaderConfiguration callback received null input");

    if (values->has_virtual_key_quiet_time != 0) {
        config->virtualKeyQuietTime =
                milliseconds_to_nanoseconds(values->virtual_key_quiet_time_millis);
    }

    config->excludedDeviceNames.clear();
    for (size_t i = 0; i < values->excluded_name_count; ++i) {
        config->excludedDeviceNames.push_back(toModifiedUtf8(values->excluded_names[i]));
    }

    config->portAssociations.clear();
    for (size_t i = 0; i < values->port_count; ++i) {
        const NativeInputStringPair& pair = values->ports[i];
        const std::string display = toModifiedUtf8(pair.value);
        uint8_t port;
        if (!android::base::ParseUint(display, &port)) {
            ALOGE("Could not parse entry in port configuration file, received: %s",
                  display.c_str());
            continue;
        }
        config->portAssociations.insert({toModifiedUtf8(pair.key), port});
    }

    config->uniqueIdAssociations.clear();
    for (size_t i = 0; i < values->unique_id_count; ++i) {
        const NativeInputStringPair& pair = values->unique_ids[i];
        config->uniqueIdAssociations.insert({toModifiedUtf8(pair.key), toModifiedUtf8(pair.value)});
    }

    config->deviceTypeAssociations.clear();
    for (size_t i = 0; i < values->device_type_count; ++i) {
        const NativeInputStringPair& pair = values->device_types[i];
        config->deviceTypeAssociations.insert(
                {toModifiedUtf8(pair.key), toModifiedUtf8(pair.value)});
    }

    config->keyboardLayoutAssociations.clear();
    for (size_t i = 0; i < values->keyboard_layout_count; ++i) {
        const NativeInputStringPair& pair = values->keyboard_layouts[i];
        std::string layout = toModifiedUtf8(pair.value);
        const size_t comma = layout.find(',');
        std::string languageTag = layout.substr(0, comma);
        std::string layoutType = layout.substr(comma + 1);
        config->keyboardLayoutAssociations.insert(
                {toModifiedUtf8(pair.key),
                 android::KeyboardLayoutInfo(std::move(languageTag), std::move(layoutType))});
    }

    if (values->has_pointer_gesture_timing != 0) {
        config->pointerGestureTapInterval =
                milliseconds_to_nanoseconds(values->hover_tap_timeout_millis);
        const int32_t tapDragInterval = std::max(std::min(values->long_press_timeout_millis - 100,
                                                          values->double_tap_timeout_millis),
                                                 values->hover_tap_timeout_millis);
        config->pointerGestureTapDragInterval = milliseconds_to_nanoseconds(tapDragInterval);
    }
    if (values->has_hover_tap_slop != 0) {
        config->pointerGestureTapSlop = values->hover_tap_slop;
    }

    policy->applyReaderConfiguration(config);
}

extern "C" void native_input_apply_dispatcher_configuration(void* configuration,
                                                            uint8_t has_key_repeat_timeout,
                                                            int32_t key_repeat_timeout_millis,
                                                            uint8_t has_key_repeat_delay,
                                                            int32_t key_repeat_delay_millis) {
    auto* config = static_cast<android::InputDispatcherConfiguration*>(configuration);
    LOG_ALWAYS_FATAL_IF(config == nullptr,
                        "InputDispatcherConfiguration callback received null input");
    if (has_key_repeat_timeout != 0) {
        config->keyRepeatTimeout = milliseconds_to_nanoseconds(key_repeat_timeout_millis);
    }
    if (has_key_repeat_delay != 0) {
        config->keyRepeatDelay = milliseconds_to_nanoseconds(key_repeat_delay_millis);
    }
}
