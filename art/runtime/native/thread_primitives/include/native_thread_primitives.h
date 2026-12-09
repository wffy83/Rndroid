/*
 * Copyright (C) 2011 The Android Open Source Project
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

// Native peer and monitor operations. java.lang.Thread's blocker/sleep facade remains libcore.
#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#ifdef __cplusplus
#define NATIVE_THREAD_NOEXCEPT noexcept
#else
#define NATIVE_THREAD_NOEXCEPT
#endif
#ifdef __cplusplus
extern "C" {
#endif
// One process-shared TLS peer per real thread; acquire/release preserve its identity after exit.
void* native_thread_peer_current_acquire(void) NATIVE_THREAD_NOEXCEPT;
// ART Thread's original pending exception slot, on the current peer only. Context and its
// synchronous non-unwinding operations remain valid until handled/replaced. set transfers
// one failure lease; handle clears the slot BEFORE dispatch and releases at the original catch.
typedef struct NativeThreadPendingFailure {
    void* context;
    void (*dispatch)(void*, const void*);
    void (*release)(void*);
    void (*describe)(const void*, void*, void (*)(void*, const uint8_t*, size_t));
    // Actual producer-owned BorrowedException field, live until context's release.
    // The C++ peer only retains/transfers it alongside that lease. Platform Rust
    // reads this explicit typed projection; no summary function is called by C++.
    const void* readout;
    // Optional owned Rust UncaughtFailure projection on the SAME pending lease.
    // This aliases context; C++ only stores/transfers it and never invokes it.
    // Unknown/borrowed producers use null. JNI return transfers it in Rust.
    void* original_exception;
} NativeThreadPendingFailure;
void native_thread_peer_set_pending_failure(NativeThreadPendingFailure failure) NATIVE_THREAD_NOEXCEPT;
// Original current Thread.GetException/ClearException. Transfers the old lease,
// leaving the SAME pending slot empty before any exception getter or logging callback.
// False leaves output untouched, avoiding a null function table in Rust.
bool native_thread_peer_take_pending_failure(NativeThreadPendingFailure* output) NATIVE_THREAD_NOEXCEPT;
void native_thread_peer_handle_pending_failure(void) NATIVE_THREAD_NOEXCEPT;
// FinishStartup's assertion, not an uncaught handler or an attachment-failure conversion.
// Diagnostic capability preserves original failure text and the actual Native capture;
// Java source-location projection is not implied by the pending-state/termination contract.
void native_thread_peer_assert_no_pending_failure(void) NATIVE_THREAD_NOEXCEPT;
// Current OS scheduling/name facts, without a Java peer construction protocol.
int native_thread_peer_current_priority(void) NATIVE_THREAD_NOEXCEPT;
// ABI-INTEROP: pthread_getname_np
void native_thread_peer_current_name(void* context,
    void (*receive)(void*, const uint8_t*, size_t)) NATIVE_THREAD_NOEXCEPT;
// Original CreateCallback's name/priority application, on the created thread before run.
// A non-null name is borrowed UTF-16; null preserves the inherited OS-thread name.
void native_thread_peer_apply_current_metadata(const uint16_t* name, size_t length,
    int priority) NATIVE_THREAD_NOEXCEPT;
void native_thread_peer_retain(void* peer) NATIVE_THREAD_NOEXCEPT;
void native_thread_peer_release(void* peer) NATIVE_THREAD_NOEXCEPT;
// interrupt0 only: java.lang.Thread must separately preserve blockerLock/callback semantics.
void native_thread_peer_interrupt0(void* peer) NATIVE_THREAD_NOEXCEPT;
int native_thread_peer_is_interrupted(void* peer) NATIVE_THREAD_NOEXCEPT;
int native_thread_peer_is_alive(void* peer) NATIVE_THREAD_NOEXCEPT;
int native_thread_peer_interrupted(void) NATIVE_THREAD_NOEXCEPT;
// ABI-INTEROP: libcore's native join/sleep. 0=complete, 1=interrupted (consumed).
// A join retains its borrowed peer throughout; millis is nonnegative, zero is indefinite.
int native_thread_peer_join(void* peer, int64_t millis) NATIVE_THREAD_NOEXCEPT;
// Current peer only; nanos is strictly positive, with a monotonic deadline.
int native_thread_peer_sleep(int64_t nanos) NATIVE_THREAD_NOEXCEPT;
// Original relative park: zero is untimed; positive values are nanoseconds. Current peer only.
// Unpark returns zero for a terminated peer; libcore retains unparkedBeforeStart in that case.
// Neither operation clears interruption.
void native_thread_peer_park(int64_t nanos) NATIVE_THREAD_NOEXCEPT;
int native_thread_peer_unpark(void* peer) NATIVE_THREAD_NOEXCEPT;

// Original Thread peer's libcore object association. Current-thread-only, bind exactly once.
// The owned control block is retained until OS exit; callbacks must not unwind.
// Termination follows peer invalidation, then release drops this association's ownership.
void* native_thread_peer_current_object(void) NATIVE_THREAD_NOEXCEPT;
void native_thread_peer_bind_current_object(void* object, void (*terminated)(void*), void (*release)(void*)) NATIVE_THREAD_NOEXCEPT;

// Creator-only phases of original ART CreateNativeThread/CreateCallback. These do not
// implement Thread construction/start, permission gates, metadata or uncaught dispatch.
// create_bound consumes one object reference and returns one peer reference. The Thread
// owner publishes that peer BEFORE start, retaining it across start's entire invocation.
void* native_thread_peer_create_bound(void* object, void (*terminated)(void*), void (*release)(void*)) NATIVE_THREAD_NOEXCEPT;
// stack_size is the original Thread.stackSize converted to size_t, NOT a resolved size.
// This owner applies Runtime's default for zero, the original 1 MiB native allowance,
// PTHREAD_STACK_MIN and page alignment. ART-only interpreter/overflow reserve is removed.
// Reports pthread_create's error number (not errno) and the actual resolved native stack size.
typedef struct NativeThreadStartResult {
    int32_t error;
    uint64_t stack_size;
    void* failure;
} NativeThreadStartResult;
// On success the child owns one extra peer
// reference, runs the original preparation/run/uncaught entry, then unregisters before pthread
// TLS teardown. run must not unwind or independently detach. The caller's handle is borrowed.
// On pthread failure, failed runs synchronously while this nativeCreate frame is still live.
// It clears the caller's nativePeer/association before constructing its owned error payload.
// The returned opaque reference transfers unchanged to the caller; this owner never reads it.
NativeThreadStartResult native_thread_peer_start(void* peer, size_t stack_size,
    void (*run)(void*), void* context,
    void* (*failed)(void*, void*, int32_t, uint64_t)) NATIVE_THREAD_NOEXCEPT;
// Original CreateNativeThread pthread failure message, using ART's actual PrettySize and libc
// strerror in this owner. report borrows the temporary UTF-8 text, must not unwind or retain it.
void native_thread_peer_start_error_message(int32_t error, uint64_t stack_size, void* context,
    void (*report)(void*, const uint8_t*, size_t)) NATIVE_THREAD_NOEXCEPT;
// Only before successful start: drops the object association without termination callbacks.
// Does not release the borrowed peer. Caller still owns nativePeer clearing and group rollback.
void native_thread_peer_abandon_unstarted(void* peer) NATIVE_THREAD_NOEXCEPT;

// Monitor lifetime must cover all entrants/waiters. enter/exit/wait operate on current thread.
// 0=success, 1=interrupted (cleared before reacquiring), 2=not owner, 3=bad timeout.
void* native_monitor_create(void) NATIVE_THREAD_NOEXCEPT;
void native_monitor_destroy(void* monitor) NATIVE_THREAD_NOEXCEPT;
void native_monitor_enter(void* monitor) NATIVE_THREAD_NOEXCEPT;
int native_monitor_exit(void* monitor) NATIVE_THREAD_NOEXCEPT;
// Same actual monitor owner; no Thread/peer creation. Missing TLS or an
// unowned monitor returns false. monitor is a live loan.
bool native_monitor_is_held_by_current_thread(void* monitor) NATIVE_THREAD_NOEXCEPT;
int native_monitor_wait(void* monitor, int64_t millis, int32_t nanos) NATIVE_THREAD_NOEXCEPT;
int native_monitor_notify(void* monitor, int all) NATIVE_THREAD_NOEXCEPT;
#ifdef __cplusplus
}
#endif

#undef NATIVE_THREAD_NOEXCEPT
