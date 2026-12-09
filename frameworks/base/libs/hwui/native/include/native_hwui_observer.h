/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeHwuiObserverReference {
    const void* context;
    void (*retain)(const void*);
    void (*release)(const void*);
    bool (*notify)(const void*, void**);
    void (*pend_failure)(void*);
} NativeHwuiObserverReference;
__attribute__((visibility("default"))) void* native_hwui_observer_create(const NativeHwuiObserverReference*, bool);
__attribute__((visibility("default"))) void native_hwui_observer_release(void*);
__attribute__((visibility("default"))) int32_t native_hwui_observer_get_next_buffer(void*, int64_t*, size_t);
#ifdef __cplusplus
}
#endif
