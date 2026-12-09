// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdbool.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeSurfaceCommittedFailure {
    void* original;
    const char* summary;
} NativeSurfaceCommittedFailure;
typedef struct NativeSurfaceCommittedReference {
    void* context;
    void (*invoke)(void*, NativeSurfaceCommittedFailure*);
    void (*release)(void*);
} NativeSurfaceCommittedReference;
// ABI-INTEROP: original nativeAddTransactionCommittedListener/NewGlobalRef.
__attribute__((visibility("default")))
void native_surface_control_transaction_add_committed_listener(void* transaction,
        NativeSurfaceCommittedReference callback);
// ABI-INTEROP: original nativeSetExtendedRangeBrightness.
__attribute__((visibility("default")))
void native_surface_control_transaction_set_extended_range_brightness(void* transaction,
        void* surface, float current_buffer_ratio, float desired_ratio);
// ABI-INTEROP: nativeReadTransactionFromParcel / nativeWriteTransactionToParcel
// Synchronously borrows the original platform Parcel; the read result transfers
// the same libgui Transaction to its existing create/destroy owner.
__attribute__((visibility("default")))
void* native_surface_control_transaction_read_from_parcel(void* borrowed_parcel);
__attribute__((visibility("default")))
void native_surface_control_transaction_write_to_parcel(void* transaction,
        void* borrowed_parcel, bool clear_after_write);
// ABI-INTEROP: nativeSanitize / nativeUnsetBuffer
// Same original synchronous libgui calls, without new precondition checks.
// ABI-INTEROP: nativeClearTransaction
__attribute__((visibility("default")))
void native_surface_control_transaction_clear(void* transaction);
__attribute__((visibility("default")))
void native_surface_control_transaction_sanitize(void* transaction, int32_t pid, int32_t uid);
__attribute__((visibility("default")))
void native_surface_control_transaction_unset_buffer(void* transaction, void* surface);
// API: M:android.view.SurfaceControl.Transaction#setAlpha(android.view.SurfaceControl,float)
// Synchronously borrows the same mature libgui Transaction and SurfaceControl.
// No retain, extra range check or replacement status/exception producer.
__attribute__((visibility("default")))
void native_surface_control_transaction_set_alpha(void* transaction, void* surface, float alpha);
// ABI-HOME-SURFACE-FOCUS: android.view.SurfaceControl.Transaction#setColorSpaceAgnostic(SurfaceControl,boolean)
// Same synchronous Transaction/SurfaceControl borrow; libgui retains its status.
__attribute__((visibility("default")))
void native_surface_control_transaction_set_color_space_agnostic(void* transaction,
        void* surface, bool agnostic);
// ABI-INTEROP: nativeSetFlags
__attribute__((visibility("default")))
void native_surface_control_transaction_set_secure(void* transaction, void* surface, bool secure);
void native_surface_control_transaction_set_opaque(void* transaction, void* surface, bool opaque);
// ABI-INTEROP: original nativeSetTransformHint.
__attribute__((visibility("default")))
void native_surface_control_set_transform_hint(void* surface, int32_t hint);
// ABI-INTEROP: nativeSetColor
__attribute__((visibility("default")))
void native_surface_control_transaction_set_color(void* transaction, void* surface, const float* color);
// ABI-INTEROP: nativeSetFixedTransformHint
__attribute__((visibility("default")))
void native_surface_control_transaction_set_fixed_transform_hint(void* transaction, void* surface, int32_t rotation);
// ABI-INTEROP: nativeSetWindowCrop
__attribute__((visibility("default")))
void native_surface_control_transaction_set_crop(void* transaction, void* surface,
        int32_t left, int32_t top, int32_t right, int32_t bottom);
// ABI-INTEROP: nativeSetCornerRadius
__attribute__((visibility("default")))
void native_surface_control_transaction_set_corner_radius(void* transaction, void* surface, float radius);
void native_surface_control_transaction_set_shadow_radius(void* transaction, void* surface, float radius);
// ABI-INTEROP: nativeSetMatrix
__attribute__((visibility("default")))
void native_surface_control_transaction_set_matrix(void* transaction, void* surface,
        float dsdx, float dtdx, float dtdy, float dsdy);
// ABI-INTEROP: nativeSetFrameTimelineVsync
__attribute__((visibility("default")))
void native_surface_control_transaction_set_frame_timeline_vsync(void* transaction, int64_t vsync_id);
// ABI-INTEROP: nativeSetAnimationTransaction
__attribute__((visibility("default")))
void native_surface_control_transaction_set_animation_transaction(void* transaction);
// ABI-INTEROP: nativeSetFocusedWindow
__attribute__((visibility("default")))
void native_surface_control_transaction_set_focused_window(void* transaction,
        struct AIBinder* token, const char* name, int32_t display_id);
// ABI-INTEROP: nativeRemoveCurrentInputFocus
__attribute__((visibility("default")))
void native_surface_control_transaction_remove_current_input_focus(void* transaction, int32_t display_id);
// ABI-INTEROP: nativeSetFrameRateSelectionPriority
__attribute__((visibility("default")))
void native_surface_control_transaction_set_frame_rate_selection_priority(void* transaction,
        void* surface, int32_t priority);
// ABI-INTEROP: nativeSetFrameRate
__attribute__((visibility("default")))
void native_surface_control_transaction_set_frame_rate(void* transaction,
        void* surface, float frame_rate, int32_t compatibility, int32_t strategy);
#ifdef __cplusplus
}
#endif
