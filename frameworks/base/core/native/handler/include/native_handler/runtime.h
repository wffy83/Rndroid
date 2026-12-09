// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#ifndef NATIVE_HANDLER_RUNTIME_H
#define NATIVE_HANDLER_RUNTIME_H

#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

// Internal, unfinished owner ABI, not a released APP SDK. Callback/dispatch transfer and product
// client selection are not complete. A client must not link a second Rust queue implementation.
// All handles originate from this owner; no client reads their representation. Queue/Handler
// references can cross threads; Looper handles can only be used/released on their creating thread.
// Every returned non-null queue/Handler owns one reference. Retain before sharing, release once
// per reference, and keep the Runtime loaded while any handles or thread registrations are live.
// Ordinary operations require live non-null handles. Release accepts null. No C++/Rust exception
// may unwind through this boundary.

// Prepare status: 0 success; -1 native initialization; -2 wrong thread; -3 already prepared;
// -4 main already prepared; -5 main cannot quit; -6 thread initialization; -22 invalid output.
// Failed main publication retains the ordinary per-thread registration, matching AOSP order.
// name is the calling owner's complete UTF-8 construction name, with no NUL (null only if empty).
// Internal ABI changed with its client; older two-argument prepare callers must not be used.
int32_t native_handler_runtime_prepare(bool main, const uint8_t* name, size_t length, void** looper);
void native_handler_runtime_looper_release(void* looper);
const void* native_handler_runtime_looper_queue(const void* looper);
const void* native_handler_runtime_current_queue(void);
const void* native_handler_runtime_main_handler(void);
bool native_handler_runtime_has_main_looper(void);
bool native_handler_runtime_is_current_main_thread(void);

// Actual HandlerThread(String,int)/Thread.start/getLooper/getThreadId SDK objects. Construct
// transfers one opaque original class instance without starting it. Failure transfers an owned
// Runtime failure with its original Throwable readout; output is written only on success.
void* native_handler_thread_sdk_construct(const uint16_t* name, size_t length,
        int32_t priority, const void** thread);
void native_handler_thread_sdk_release(const void* thread);
void* native_handler_thread_sdk_start(const void* thread);
// Blocks/returns null exactly as original getLooper; non-null owns one Runtime queue reference.
const void* native_handler_thread_sdk_get_looper(const void* thread);
int32_t native_handler_thread_sdk_get_thread_id(const void* thread);
// Actual Handler(Looper): null queue throws the original NPE, not a substitute queue/panic.
// Success transfers one Handler reference; release of either object never implicitly quits.
void* native_handler_sdk_new_on_queue(const void* queue, const void** handler);

void native_handler_runtime_queue_retain(const void* queue);
void native_handler_runtime_queue_release(const void* queue);
// Original MessageQueue.getLooper Native association. Owns a libutils Looper reference, not
// another poller. Returns null after native peer disposal. Release using the paired function.
void* native_handler_runtime_acquire_platform_looper(const void* queue);
void native_handler_runtime_release_platform_looper(void* looper);
// Consumes an owned Runtime failure, recording it for rethrow after nativePollOnce.
// Like NativeMessageQueue.raiseException, calling outside that queue's native callback is fatal.
// operation is a live NUL-terminated string. Never unwinds across the Native callback frame.
void native_handler_runtime_raise_native_callback_failure(const void* queue, void* failure,
        const char* operation);
void native_handler_runtime_handler_retain(const void* handler);
void native_handler_runtime_handler_release(const void* handler);
const void* native_handler_runtime_queue_handler(const void* queue, bool asynchronous, bool shared);
// Same Handler identity with one original Callback dispatcher. Non-null binding is borrowed only
// during derivation; success takes its context, rejection leaves it with the original caller.
// Local Rc access/release stays on its published MAIN queue. A constructor-issued resident
// Arc is thread-safe; its independent code source covers foreign release through RETURN.
typedef struct native_handler_local_dispatcher_binding {
    void* context;
    void (*release)(void* context);
    bool resident;
    // Nullable borrowed native_application_abi::Reference; cloned before context is accepted.
    const void* source;
} native_handler_local_dispatcher_binding;
const void* native_handler_runtime_derive_handler(const void* handler, bool asynchronous, bool shared,
        const native_handler_local_dispatcher_binding* local);
bool native_handler_runtime_same_queue(const void* a, const void* b);
bool native_handler_runtime_same_looper(const void* a, const void* b);
bool native_handler_runtime_same_handler(const void* a, const void* b);
bool native_handler_runtime_queue_on_current_thread(const void* queue);
bool native_handler_runtime_handler_on_current_thread(const void* handler);
bool native_handler_runtime_queue_idle(const void* queue);
bool native_handler_runtime_queue_polling(const void* queue);
// Synchronous borrowed UTF-8 construction name, retained in the original shared Looper owner.
void native_handler_runtime_queue_thread_name(const void* queue,
        void (*callback)(void*, const uint8_t*, size_t), void* context);
void native_handler_runtime_queue_trace_configure(const void* queue, uint64_t trace_tag);
void native_handler_runtime_queue_slow_configure(const void* queue, uint64_t dispatch_ms,
                                               uint64_t delivery_ms);

// Barrier status: 0 success; -1 queue closed; -2 missing/already removed token; -22 invalid output.
// Token output is written only on success. at_current_time ignores when_ms and reads owner uptime.
int32_t native_handler_runtime_barrier_post(const void* queue, bool at_current_time, uint64_t when_ms,
                                          int32_t* token);
int32_t native_handler_runtime_barrier_remove(const void* queue, int32_t token);
uint64_t native_handler_runtime_object_token(void);
uint64_t native_handler_runtime_callback_token(void);

// Stateless calls through the original platform bridge. Thread-operation status is 0 or -errno.
uint64_t native_handler_runtime_uptime_millis(void);
uint64_t native_handler_runtime_elapsed_realtime_millis(void);
int32_t native_handler_runtime_current_tid(void);
int32_t native_handler_runtime_move_thread_to_system_cpuset(int32_t tid);
int32_t native_handler_runtime_move_thread_to_top_app_sched_group(int32_t tid);

// Internal callback transport, not Java object/exception compatibility. No callback may unwind.
// Failure context is immutable/thread-safe, retains the original owner's error/stack information,
// callback code is process-resident. describe returns borrowed UTF-8 (null only if empty).
// Null original: missing callbacks return null without taking context. Success takes context.
// Takes context; describe reads only data owned by context; release destroys it.
typedef const uint8_t* (*native_handler_describe_failure)(void* context, size_t* length);
typedef void (*native_handler_release_capability)(void* context);
void* native_handler_runtime_failure_create(void* context, native_handler_describe_failure describe,
                                          native_handler_release_capability release);
// Narrow Thread carrier; no C++ object or Rust error layout crosses this interface. The complete
// repr(C) declaration is owned by native_thread_abi. Only original producer operations are used.
struct native_thread_uncaught_failure;
// Takes one error payload reference from the pointed-to carrier (the carrier itself is borrowed).
void* native_handler_runtime_failure_from_uncaught(const struct native_thread_uncaught_failure* error);
// A valid non-null borrowed error ALWAYS writes one independent owned lease.
// The bool reports existing structured diagnostics only. A false return still
// owns an opaque actual error: release its payload once when it is not consumed.
bool native_handler_runtime_failure_uncaught(const void* error,
                                            struct native_thread_uncaught_failure* output);
// clone borrows the input and returns another owned handle to the same error, not the same wrapper.
void* native_handler_runtime_failure_clone(const void* error);
void native_handler_runtime_failure_release(void* error);
bool native_handler_runtime_same_failure(const void* a, const void* b);
// Returns full UTF-8 length; copies min(length, capacity) bytes, without NUL. Null buffer if cap=0.
size_t native_handler_runtime_failure_describe(const void* error, uint8_t* buffer, size_t capacity);

typedef struct native_handler_scheduling_options {
    int32_t what;
    uint32_t flags; // 1 async, 2 object present, 4 equality present, 8 callback present; no other bits.
    uint64_t object_token;
    uint64_t equality_key;
    uint64_t callback_token;
} native_handler_scheduling_options;
// Dispatch borrows the typed payload; returns null or one owned Runtime failure handle. Error
// data/code must remain valid independently after payload release. Context must be transferable
// between threads. Release may run on dispatch, cancellation, rejection, or thread exit; exactly
// once, outside queue locks. Context must keep callback/release code loaded throughout.
// local_dispatcher borrows the SAME original binding: local Rc on its owner or resident Arc.
// It is null for an unbound typed dispatcher. Payload and binding sources cover their own
// dispatch/release RETURN; the resident branch never casts the binding to a MAIN Rc.
typedef void* (*native_handler_dispatch_payload)(void* context, void* local_dispatcher);
// schedule: 0 absolute uptime, 1 delay, 2 front, 3 execute-or-send (when ignored for 2/3).
// -22 invalid arguments does NOT take context. All other returns take context, including -1
// queue closed and -7 callback failed. 0 accepted/executed. error is required, receives an owned
// failure on -7, null otherwise. Non-null handles/options must be live and correctly aligned.
int32_t native_handler_runtime_enqueue(const void* handler,
                                      const native_handler_scheduling_options* options,
                                      uint32_t schedule, uint64_t when, void* context,
                                      native_handler_dispatch_payload dispatch,
                                      native_handler_release_capability release, void** error,
                                      const void* source);
// Owner-thread only. poll: 0 dispatched, 1 woken, 2 quit; run: 2 quit. Negative Looper statuses,
// including -7 with an owned failure; error is required and null on all other results.
int32_t native_handler_runtime_poll_once(const void* looper, int32_t maximum_wait_ms, void** error);
int32_t native_handler_runtime_run(const void* looper, void** error);
int32_t native_handler_runtime_quit(const void* queue, bool safely);

typedef struct native_handler_dispatch_info {
    uint64_t handler_id;
    int32_t what;
    uint64_t when_millis;
    bool is_callback;
} native_handler_dispatch_info;
// All callback metadata/error pointers are borrowed only for the invocation. Every callback
// returns null or an OWNED Runtime failure; returning the borrowed error requires failure_clone.
// Context must be thread-safe and keep its code loaded through the release callback's return.
// Registration -22 never takes context. No callback (including release) may unwind.
typedef void* (*native_handler_observer_start)(void*, const native_handler_dispatch_info*, uint64_t*);
typedef void* (*native_handler_observer_finish)(void*, uint64_t, const native_handler_dispatch_info*);
typedef void* (*native_handler_observer_failed)(void*, uint64_t, const native_handler_dispatch_info*, const void*);
int32_t native_handler_runtime_set_observer(void* context, native_handler_observer_start start,
    native_handler_observer_finish finish, native_handler_observer_failed failed,
    native_handler_release_capability release);
void native_handler_runtime_clear_observer(void);
typedef void* (*native_handler_idle_callback)(void*, bool* keep);
// source optionally borrows the original immutable Reference (same existing
// source ABI). Its independent root survives callback and actual release RETURN,
// including a local capability's deferred reclamation on the original owner.
int32_t native_handler_runtime_add_idle(const void* queue, void* context,
    native_handler_idle_callback callback, native_handler_release_capability release,
    bool local, uint64_t* token, const void* source);
bool native_handler_runtime_remove_idle(const void* queue, uint64_t token);
typedef void* (*native_handler_fd_callback)(void*, int32_t fd, int32_t events, int32_t* next_events);
// add_fd takes context on all results other than -22, including disposed=-32 and successful
// no-op or events=0 removal. FD ownership stays with the caller. Failure surfaces after poll.
int32_t native_handler_runtime_add_fd(const void* queue, int32_t fd, int32_t events, void* context,
    native_handler_fd_callback callback, native_handler_release_capability release);
bool native_handler_runtime_remove_fd(const void* queue, int32_t fd);

// Matching stays in the original Handler owner. has_* flags distinguish null from token value 0.
bool native_handler_runtime_has_pending(const void* handler);
bool native_handler_runtime_has_messages(const void* handler, int32_t what, bool has_token, uint64_t token);
bool native_handler_runtime_has_equal_messages(const void* handler, int32_t what, bool has_key, uint64_t key);
bool native_handler_runtime_has_callback(const void* handler, uint64_t callback, bool has_token, uint64_t token);
// Removal: 0 success, -2 shared-null rejection, -22 null count (no mutation). count is written
// only on success. Plain remove_messages and remove_callbacks preserve their original null rules.
int32_t native_handler_runtime_remove_messages(const void* handler, int32_t what, size_t* count);
int32_t native_handler_runtime_remove_messages_with_token(const void* handler, int32_t what, bool has_token, uint64_t token, size_t* count);
int32_t native_handler_runtime_remove_equal_messages(const void* handler, int32_t what, bool has_key, uint64_t key, size_t* count);
int32_t native_handler_runtime_remove_callbacks(const void* handler, uint64_t callback, bool has_token, uint64_t token, size_t* count);
int32_t native_handler_runtime_remove_callbacks_and_messages(const void* handler, bool has_token, uint64_t token, size_t* count);
int32_t native_handler_runtime_remove_callbacks_and_equal_messages(const void* handler, bool has_key, uint64_t key, size_t* count);

#ifdef __cplusplus
}
#endif
#endif
