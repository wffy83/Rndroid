// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Narrow Native carrier for the original VibratorManagerService.NativeWrapper.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Transfers one listener reference. Callbacks must not unwind across C. The service-side
// callback implements the original Android thread attachment and weak-owner listener semantics.
typedef struct NativeVibratorManagerListener {
    void* context;
    void (*complete)(void* context, int64_t vibration_id);
    void (*release)(void* context);
} NativeVibratorManagerListener;
void* native_vibrator_manager_create(NativeVibratorManagerListener listener);
void native_vibrator_manager_destroy(void* service);
int64_t native_vibrator_manager_capabilities(void* service);
void native_vibrator_manager_ids(void* service, void* output,
    void (*receive)(void* output, bool present, const int32_t* ids, size_t count));
void native_vibrator_manager_cancel_synced(void* service);
bool native_vibrator_manager_prepare_synced(void* service, const int32_t* ids, size_t count);
bool native_vibrator_manager_trigger_synced(void* service, int64_t vibration_id);
#ifdef __cplusplus
}
#endif
