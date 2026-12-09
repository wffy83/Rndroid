// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Same current OS-thread control block, without Java/JNI attachment state.
#pragma once
#ifdef __cplusplus
extern "C" {
#endif
const void* native_thread_current_acquire(void);
void native_thread_release(const void* thread);
#ifdef __cplusplus
}
#endif
