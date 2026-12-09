// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original sun.nio.ch.NativeThread native operations, without JNI/VM objects.
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Install the original handler once during runtime initialization, before preload/fork.
// Returns sigaction's result and preserves errno on failure.
int native_nio_thread_initialize(void);
int64_t native_nio_thread_current(void);
// The handle must belong to a live pthread held by NativeThreadSet until removal.
// Returns pthread_kill's result; error is the original errno-based diagnostic on failure.
int native_nio_thread_signal(int64_t thread, int* error);
#ifdef __cplusplus
}
#endif
