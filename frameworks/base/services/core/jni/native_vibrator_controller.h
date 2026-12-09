// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native carrier for the original VibratorController.NativeWrapper and VibratorInfo.Builder.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeVibratorControllerListener {
    void* context;
    void (*complete)(void*, int32_t vibrator_id, int64_t vibration_id);
    void (*release)(void*);
} NativeVibratorControllerListener;
// Borrowed synchronous builder calls, in the same order as the original getInfo JNI method.
// Callbacks cannot unwind, retain the builder context, or move its fields to a second authority.
typedef struct NativeVibratorInfoBuilder {
    void* context;
    void (*capabilities)(void*, int64_t);
    void (*supported_effects)(void*, const int32_t*, size_t);
    void (*supported_braking)(void*, const int32_t*, size_t);
    void (*pwle_primitive_duration_max)(void*, int32_t);
    void (*pwle_size_max)(void*, int32_t);
    void (*supported_primitive)(void*, int32_t, int32_t);
    void (*primitive_delay_max)(void*, int32_t);
    void (*composition_size_max)(void*, int32_t);
    void (*q_factor)(void*, float);
    void (*frequency_profile)(void*, float resonant, float minimum, float resolution,
                              const float* amplitudes, size_t count);
} NativeVibratorInfoBuilder;
void* native_vibrator_controller_create(int32_t id, NativeVibratorControllerListener listener);
void native_vibrator_controller_destroy(void* wrapper);
bool native_vibrator_controller_available(void* wrapper);
bool native_vibrator_controller_info(void* wrapper, const NativeVibratorInfoBuilder* builder);
void native_vibrator_controller_off(void* wrapper);
void native_vibrator_controller_external_control(void* wrapper, bool enabled);
int64_t native_vibrator_controller_on(void* wrapper, int64_t timeout_ms, int64_t vibration_id);
int64_t native_vibrator_controller_perform(void* wrapper, int64_t effect, int64_t strength,
                                          int64_t vibration_id);
void native_vibrator_controller_set_amplitude(void* wrapper, float amplitude);
#ifdef __cplusplus
}
#endif
