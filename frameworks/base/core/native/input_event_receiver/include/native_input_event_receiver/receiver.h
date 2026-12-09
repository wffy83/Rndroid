/*
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// The original receiver weak reference is upgraded once per consumeEvents frame.
// The resulting lease retains the actual receiver/Window Root and its code source;
// it is not a borrowed main-local projection. Native events remain borrowed only
// until input_event returns: that callback must obtain the original owned
// KeyEvent/MotionEvent before giving it to the Java-replacement consumer.
typedef struct NativeInputReceivedResult {
    bool event_obtained;
    void* failure;
} NativeInputReceivedResult;
typedef struct NativeInputReceiverCallbacks {
    void* context;
    // Returns an owned failure, or null. A non-null *output is the owned
    // callback lease; null output without failure is actual weak retirement.
    void* (*acquire_receiver)(void* context, void** output);
    void (*release_receiver)(void* receiver);
    NativeInputReceivedResult (*input_event)(void* receiver, uint32_t sequence, int32_t kind,
                                             const void* borrowed_event);
    void* (*focus)(void* receiver, bool has_focus);
    void* (*capture)(void* receiver, bool enabled);
    void* (*drag)(void* receiver, bool exiting, float x, float y);
    void* (*touch_mode)(void* receiver, bool in_touch_mode);
    void* (*batch_pending)(void* receiver, int32_t source);
    // Creates the original RuntimeException with the native JNI message. The
    // synchronous ASCII message is borrowed; one owned CallbackFailure returns.
    void* (*exception)(void* context, const char* message);
    void (*release_context)(void* context);
} NativeInputReceiverCallbacks;

// `retained_channel` is a live InputChannel strong-reference lease. `owned_queue` is one
// transferred Handler Runtime queue reference. `context` is taken even when creation fails.
// The receiver copies the exact shared_ptr channel during the synchronous visitor and
// binds its fd to that queue's original platform Looper, without creating a thread/Looper.
// Dispose removes the fd callback before dropping the Receiver's channel reference.
// The Framework InputChannel wrapper is disposed separately by its original owner.
void native_input_event_receiver_dispose(void* receiver);
void native_input_event_receiver_release(void* receiver);

// Original nativeInit/Dispose/Finish/Consume/Report peers for the actual base
// receiver and WindowInputEventReceiver. No automatic KEY/MOTION acknowledgement
// is performed: finish uses the original sequence saved by dispatchInputEvent.
// Creation consumes queue/callback context on both success and failure. Every
// non-null returned failure transfers its original Runtime lease to the caller.
void* native_input_event_receiver_init(void* retained_channel, const void* owned_queue,
        const NativeInputReceiverCallbacks* callbacks, void** output);
void* native_input_event_receiver_finish(void* receiver, uint32_t sequence, bool handled);
void* native_input_event_receiver_consume_batch(void* receiver, int64_t frame_time,
                                               bool* consumed);
void* native_input_event_receiver_report_timeline(void* receiver, int32_t event_id,
                                                int64_t gpu_completed, int64_t present);

// These accessors inspect the same copied MotionEvent owned by the dispatched
// InputEvent. The WMS listener view borrows it synchronously until the original
// PointerEventDispatcher finally finishes/recycles it, not a transport slot.
int32_t native_input_motion_source(const void* motion);
int32_t native_input_motion_display_id(const void* motion);
int32_t native_input_motion_action(const void* motion);
int32_t native_input_motion_action_masked(const void* motion);
int32_t native_input_motion_action_index(const void* motion);
int32_t native_input_motion_classification(const void* motion);
int32_t native_input_motion_pointer_count(const void* motion);
int32_t native_input_motion_pointer_id(const void* motion, int32_t pointer_index);
int64_t native_input_motion_event_time_ns(const void* motion);
int32_t native_input_motion_history_size(const void* motion);
int64_t native_input_motion_historical_event_time_ns(const void* motion, int32_t history_position);
float native_input_motion_historical_x(const void* motion, int32_t pointer_index,
                                       int32_t history_position);
float native_input_motion_historical_y(const void* motion, int32_t pointer_index,
                                       int32_t history_position);
bool native_input_motion_is_touch_event(const void* motion);
float native_input_motion_x(const void* motion, int32_t pointer_index);
float native_input_motion_y(const void* motion, int32_t pointer_index);
float native_input_motion_raw_x(const void* motion, int32_t pointer_index);
float native_input_motion_raw_y(const void* motion, int32_t pointer_index);
float native_input_motion_cursor_x(const void* motion);
float native_input_motion_cursor_y(const void* motion);

#ifdef __cplusplus
}
#endif
