/*
 * Copyright (C) 2010 The Android Open Source Project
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

#include <stdint.h>
#include <stdbool.h>

// Borrowed strings are consumed synchronously. HAL results retain their original bool/void
// distinction: unsupported modes and ignored wakelock return codes are not exceptions.
#ifdef __cplusplus
extern "C" {
#endif
void native_power_manager_init();
void native_power_manager_acquire_suspend_blocker(const char* name);
void native_power_manager_release_suspend_blocker(const char* name);
void native_power_manager_set_auto_suspend(bool enabled);
void native_power_manager_set_boost(int32_t boost, int32_t duration_ms);
bool native_power_manager_set_mode(int32_t mode, bool enabled);
bool native_power_manager_force_suspend();
#ifdef __cplusplus
}
#endif

#ifdef __cplusplus
// The original PMS nativeInit's one strong service reference. These callbacks
// are the Rust/C++ language boundary, never a Rust-owner forwarding interface.
struct NativePowerUserActivitySource {
    void* context;
    void* (*invoke)(void*, int64_t, int32_t, int32_t, int32_t);
    void (*retain)(void*);
    void (*release)(void*);
    void (*complete)(void*);
};
namespace android {
using PowerUserActivityNotify = void (*)(void*, int64_t, int32_t, int32_t, int32_t);
// Takes the one original global strong reference; its finite retain/release only clone/drop
// the same resident Rust Arc, without owner calls, locks or reentry.
void setNativePowerUserActivitySource(NativePowerUserActivitySource source);
// Sole original per-event throttle/clamp/HAL implementation, shared by the JNI
// reference carrier and the Native carrier. No controller or callback lookup here.
void dispatchPowerUserActivity(int64_t eventTimeNanos, int32_t eventType, int32_t displayId,
                              void* context, PowerUserActivityNotify notify);
void resetPowerUserActivityTimes();
// Input's original native policy call. A genuinely absent pre-init PMS is a no-op.
void nativePowerUserActivity(int64_t eventTimeNanos, int32_t eventType, int32_t displayId);
}
#endif
