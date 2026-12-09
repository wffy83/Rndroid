// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Exact, non-API BLAST exception. Context transfers to the wrapper even on sync rejection.
// invoke/release execute on the original libgui callback/destructor thread, daemon-attached
// through the existing Thread owner. No callback unwinds, posts, or keeps borrowed arguments.
typedef struct NativeBlastHangFailure {
    void* original; // same owned Runtime error, retained until the immediate native fatal
    const char* summary; // owned expanded NUL-terminated diagnostic; same fatal-only lifetime
} NativeBlastHangFailure;
typedef struct NativeBlastHangCallback {
    void* context;
    // reason is the original NUL-terminated NewStringUTF input. Non-null failure owns one
    // shared Runtime error; the native original DieIfException boundary retains it to fatal.
    void (*invoke)(void*, const char* reason, NativeBlastHangFailure*);
    void (*release)(void*);
} NativeBlastHangCallback;
typedef struct NativeBlastSyncCallback {
    void* context;
    // transaction is the original new Transaction pointer, transferred exactly once.
    // The reader adopts it even on failure; an escaping error enters the actual Thread peer.
    void (*invoke)(void*, void* transaction);
    void (*release)(void*);
} NativeBlastSyncCallback;
void* native_blast_buffer_queue_create(const char* name, bool update_destination_frame);
void native_blast_buffer_queue_destroy(void* queue);
// Independent native invocation strong, never the create/destroy obligation.
void native_blast_buffer_queue_retain_borrow(void* queue);
void native_blast_buffer_queue_release_borrow(void* queue);
void native_blast_buffer_queue_update(void* queue, void* surface_control,
                                      int32_t width, int32_t height, int32_t format);
bool native_blast_buffer_queue_is_same_surface_control(void* queue, void* surface_control);
// Native sp<Surface> protects the borrowed ANativeWindow through the synchronous original
// Surface(long) constructor. Only success acquires its strong using the existing tag;
// failure logs/clears the original constructor error and the Rust result remains null.
void native_blast_buffer_queue_get_surface(void* queue, void* context,
        bool (*construct)(void* context, void* borrowed_native_window));
// ABI-INTEROP: original Surface.nativeGetFromSurfaceControl, same native owner.
void* native_surface_get_from_surface_control(void* borrowed_native_window, void* control);
bool native_blast_buffer_queue_sync_next_transaction(void* queue, NativeBlastSyncCallback callback);
// ABI-INTEROP: original BLAST native transaction operations.
void native_blast_buffer_queue_merge_with_next_transaction(void* queue, void* transaction, int64_t frame);
void native_blast_buffer_queue_apply_pending_transactions(void* queue, int64_t frame);
void* native_blast_buffer_queue_gather_pending_transactions(void* queue, int64_t frame);
void native_blast_buffer_queue_clear_sync_transaction(void* queue);
// Null callback clears the original field. Non-null transfers context on the original setter.
void native_blast_buffer_queue_set_transaction_hang_callback(
        void* queue, const NativeBlastHangCallback* callback);
#ifdef __cplusplus
}
#endif
