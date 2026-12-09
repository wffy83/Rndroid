/*
 * Copyright 2026 The Android Open Source Project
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

struct NativeLegacyDeviceConfigCallbacks {
    const void* context;
    void (*destroy_context)(const void* context);
    int32_t (*shell_command)(const void* context, int32_t in, int32_t out, int32_t err,
                             const char* const* argv, size_t argc);
};

extern "C" void* native_settings_provider_legacy_device_config_create(
        const NativeLegacyDeviceConfigCallbacks* callbacks);
extern "C" void native_settings_provider_legacy_device_config_destroy(void* service);
extern "C" void* native_settings_provider_legacy_device_config_acquire_binder(void* service);
