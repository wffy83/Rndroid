/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2019, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! Native OS-thread handles, blocker, sleep, join and exit in the original Thread owner.
//! Java group/attachment state is absent; a current handle is bound to the same pthread TLS.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_thread;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_thread_abi::{Blocker, Failure, UncaughtFailure, Run, Construction, Identity, Name};
mod start;
mod uncaught;
mod report;
use std::{ffi::c_void, sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering}}};

extern "C" {
    fn native_art_runtime_thread_creation_forbidden() -> bool;
    fn native_thread_peer_current_acquire() -> *mut c_void;
    fn native_thread_peer_current_priority() -> i32;
    fn native_thread_peer_current_name(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_thread_peer_apply_current_metadata(name: *const u16, length: usize, priority: i32);
    fn native_thread_peer_retain(peer: *mut c_void);
    fn native_thread_peer_release(peer: *mut c_void);
    fn native_thread_peer_current_object() -> *mut c_void;
    fn native_thread_peer_bind_current_object(object: *mut c_void,
        terminated: unsafe extern "C" fn(*mut c_void), release: unsafe extern "C" fn(*mut c_void));
    fn native_thread_peer_interrupt0(peer: *mut c_void);
    fn native_thread_peer_is_alive(peer: *mut c_void) -> i32;
    fn native_thread_peer_is_interrupted(peer: *mut c_void) -> i32;
    fn native_thread_peer_interrupted() -> i32;
    fn native_thread_peer_join(peer: *mut c_void, millis: i64) -> i32;
    fn native_thread_peer_sleep(nanos: i64) -> i32;
    fn native_thread_peer_park(nanos: i64);
    fn native_thread_peer_unpark(peer: *mut c_void) -> i32;
}

#[no_mangle]
/// Original Thread.nativeCreate entry guard, before ART CreateNativeThread/pthread creation.
/// This does not check java.lang.Runtime.shuttingDown: shutdown hooks must still start there.
pub extern "C" fn native_thread_creation_forbidden() -> bool {
    unsafe { native_art_runtime_thread_creation_forbidden() }
}

struct OwnedBlocker(Blocker);
unsafe impl Send for OwnedBlocker {}
unsafe impl Sync for OwnedBlocker {}
impl Drop for OwnedBlocker {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
/// Native OS-thread control block; no Java group, daemon, attachment or ThreadLocalMap.
///
/// peer / retained native control / interrupt, park and completed-thread queries / logical exit.
/// metadata / owned name and scheduling data / same logical id across retained aliases / last handle.
/// body / same owned Runnable and real data source / invocation and release / run completion.
/// uncaught_handler / actual registered handler data / same-thread error endpoint / replacement or exit.
/// blocker / same I/O cancellation callback / registration and in-flight invocation / removal or exit.
/// start_lock and blocker_changed are private operation predicates, never Object monitors.
/// The peer association holds this same Arc through native TLS completion; termination clears
/// callback fields outside loans while that Arc and current OS-thread identity are still live.
#[repr(C)]
struct Thread {
    local_random: native_thread_abi::ThreadLocalRandomFields,
    // Original nullable nativePeer. A short field lock protects acquiring a temporary peer
    // reference, not a callback or wait. Native completion owns joiner publication.
    peer: Mutex<Option<Peer>>,
    metadata: Mutex<Option<Metadata>>,
    started: AtomicBool,
    body: Mutex<Option<Arc<OwnedRun>>>,
    // Serializes creation of this one OS thread; no user callback or field loan crosses it.
    start_lock: Mutex<()>,
    uncaught_handler: Mutex<Option<Arc<uncaught::OwnedHandler>>>,
    // Registration and in-flight cancellation are one transaction. Reentrant registration
    // from that same callback is allowed, but a different thread waits for its RETURN.
    blocker: Mutex<BlockerState>,
    blocker_changed: Condvar,
    // LockSupport's diagnostic blocker is distinct from the interruptible I/O blocker above.
    // It is a borrowed owner identity, kept alive by the synchronous park invocation.
    park_blocker: AtomicU64,
    unparked_before_start: AtomicBool,
}
#[derive(Default)]
struct BlockerState {
    value: Option<Arc<OwnedBlocker>>,
    active: Option<(usize, usize)>,
}
struct BlockerCall<'a>(&'a Thread);
impl Drop for BlockerCall<'_> {
    fn drop(&mut self) {
        let mut state = self.0.blocker.lock().unwrap();
        let (_, depth) = state.active.as_mut().expect("active blocker operation");
        *depth -= 1;
        if *depth == 0 {
            state.active = None;
            self.0.blocker_changed.notify_all();
        }
    }
}
#[derive(Clone)]
struct Metadata { name: Arc<[u16]>, configured_name: bool, identity: Identity }
enum OwnedRun {
    Sdk { body: Run, source: Option<native_application_abi::Reference> },
    Rust(Arc<dyn native_thread_abi::RustRun>),
}
unsafe impl Send for OwnedRun {}
unsafe impl Sync for OwnedRun {}
impl Drop for OwnedRun {
    fn drop(&mut self) {
        // Resident source fields retire only after foreign release has returned.
        if let Self::Sdk { body, .. } = self { unsafe { (body.release)(body.context); } }
    }
}
static THREAD_ID: AtomicI64 = AtomicI64::new(0);
fn next_id() -> i64 { THREAD_ID.fetch_add(1, Ordering::SeqCst).wrapping_add(1) }
unsafe impl Send for Thread {}
unsafe impl Sync for Thread {}
struct Peer(*mut c_void);
unsafe impl Send for Peer {}
unsafe impl Sync for Peer {}
impl Clone for Peer {
    fn clone(&self) -> Self {
        unsafe { native_thread_peer_retain(self.0); }
        Self(self.0)
    }
}
impl Drop for Peer {
    fn drop(&mut self) { unsafe { native_thread_peer_release(self.0); } }
}
impl Thread {
    fn peer(&self) -> Option<Peer> { self.peer.lock().unwrap().clone() }
    fn is_alive(&self) -> bool {
        self.peer().map_or(false, |peer| unsafe { native_thread_peer_is_alive(peer.0) != 0 })
    }
    fn interrupt0(&self) {
        if let Some(peer) = self.peer() {
            unsafe { native_thread_peer_interrupt0(peer.0); }
        }
    }
    fn replace_blocker(&self, value: Option<Arc<OwnedBlocker>>) {
        let _call = self.blocker_call();
        let old = std::mem::replace(&mut self.blocker.lock().unwrap().value, value);
        // Allocator release may reenter Thread; do not retain the short Rust reference lock.
        drop(old);
    }
    fn blocker_call(&self) -> BlockerCall<'_> {
        // Same logical control block, still bound throughout native TLS cleanup. Do not
        // consult Rust's thread-local metadata after its language TLS destructor has run.
        let current = current() as usize;
        let mut state = self.blocker.lock().unwrap();
        while state.active.is_some_and(|(owner, _)| owner != current) {
            state = self.blocker_changed.wait(state).unwrap();
        }
        if let Some((_, depth)) = state.active.as_mut() { *depth += 1; }
        else { state.active = Some((current, 1)); }
        BlockerCall(self)
    }
}
unsafe extern "C" fn terminated(object: *mut c_void) {
    // Native peer completion has already published OS termination to its actual joiners.
    let thread = &*(object as *const Thread);
    let old_peer = thread.peer.lock().unwrap().take();
    // ExitPeer still owns its TLS reference throughout this callback. Other queries hold
    // temporary references; neither field locking nor final peer release spans notification.
    drop(old_peer);
    // Release user data while TLS still owns this same Thread and its native state. An
    // arbitrary last Runnable/handler/blocker release may query current Thread or reenter
    // registration; no callback may run while the association's final Arc is being dropped.
    loop {
        let body = thread.body.lock().unwrap().take();
        let handler = thread.uncaught_handler.lock().unwrap().take();
        let blocker = {
            let _call = thread.blocker_call();
            let old = thread.blocker.lock().unwrap().value.take();
            // In edition 2021 a tail-expression MutexGuard outlives _call.
            // End the field loan before BlockerCall::drop reacquires this mutex.
            old
        };
        if body.is_none() && handler.is_none() && blocker.is_none() { break; }
        drop((body, handler, blocker));
    }
}
unsafe extern "C" fn release_object(object: *mut c_void) {
    drop(Arc::from_raw(object as *const Thread));
}
unsafe fn current_native_name() -> Arc<[u16]> {
    // ABI-INTEROP: pthread_getname_np
    unsafe extern "C" fn name(context: *mut c_void, bytes: *const u8, length: usize) {
        let bytes = std::slice::from_raw_parts(bytes, length);
        *context.cast::<Vec<u16>>() = String::from_utf8_lossy(bytes).encode_utf16().collect();
    }
    let mut units = Vec::new();
    native_thread_peer_current_name((&mut units as *mut Vec<u16>).cast(), name);
    units.into()
}
fn current() -> *const Thread {
    unsafe {
        let existing = native_thread_peer_current_object();
        if !existing.is_null() { return existing as *const Thread; }
        let metadata = Metadata { name: current_native_name(), configured_name: false, identity: Identity {
            id: next_id(), stack_size: 0, priority: native_thread_peer_current_priority(),
        }};
        let thread = Arc::new(Thread {
            local_random: native_thread_abi::ThreadLocalRandomFields::new(),
            peer: Mutex::new(Some(Peer(native_thread_peer_current_acquire()))),
            metadata: Mutex::new(Some(metadata)), started: AtomicBool::new(true), body: Mutex::new(None),
            start_lock: Mutex::new(()),
            uncaught_handler: Mutex::new(None),
            blocker: Mutex::new(BlockerState::default()), blocker_changed: Condvar::new(),
            park_blocker: AtomicU64::new(0),
            unparked_before_start: AtomicBool::new(false),
        });
        let raw = Arc::into_raw(thread);
        // This same native peer association owns the Rust object until OS-thread termination.
        // Its peer reference is safe: ExitPeer drops this association while still holding TLS's
        // peer reference, so there is no permanent Arc/peer cycle.
        native_thread_peer_bind_current_object(raw as *mut c_void, terminated, release_object);
        raw
    }
}
#[no_mangle]
/// Acquire the same current OS thread control block.
/// # Safety
/// The returned owned ABI reference must be released once; it is not a native peer/pthread.
pub unsafe extern "C" fn native_thread_current_acquire() -> *const c_void {
    let thread = current(); Arc::increment_strong_count(thread); thread.cast()
}
#[no_mangle]
/// Original CreateCallback metadata step, after binding the constructed Thread in the child.
/// # Safety
/// Only the creating entry calls this, before run/uncaught handling. The current object's
/// metadata is complete; this does not run the thread body.
pub unsafe extern "C" fn native_thread_prepare_created_current() {
    let thread = &*current();
    let metadata = thread.metadata.lock().unwrap().clone().expect("created Thread metadata");
    // Native unnamed pthreads inherit their creating OS thread's name. No Thread-N counter,
    // daemon attachment name or Java Thread.name constructor is manufactured.
    native_thread_peer_apply_current_metadata(
        if metadata.configured_name { metadata.name.as_ptr() } else { std::ptr::null() },
        metadata.name.len(), metadata.identity.priority);
    if !metadata.configured_name {
        let name = current_native_name();
        thread.metadata.lock().unwrap().as_mut().expect("created Thread metadata").name = name;
    }
}

unsafe fn construction_error(code: i32, allocation: Option<&std::collections::TryReserveError>)
    -> Construction {
    use native_throwable_text_abi::{Description, describe_display};
    use native_throwable_print_abi::leaf;
    // Keep the real constructor frame. Factory/worker replacement must not recapture later.
    let trace = native_thread_abi::native_stack_trace_capture();
    let description = if let Some(error) = allocation {
        Description::described("java.lang.OutOfMemoryError",
            (error as *const std::collections::TryReserveError).cast(),
            describe_display::<std::collections::TryReserveError>)
    } else {
        debug_assert_eq!(code, 1);
        Description::utf8("java.lang.NullPointerException", Some("name cannot be null"))
    };
    Construction::from_owned_failure(code, leaf::native_throwable_leaf_create(description, trace))
}
unsafe fn construct_sdk(name: &[u16], stack_size: i64, configured_name: bool, run: *const Run,
    source: Option<&native_application_abi::Reference>) -> Construction {
    construct_body(name, stack_size, configured_name, || run.as_ref().copied().map(|body|
        OwnedRun::Sdk { body, source: source.cloned() }))
}
/// Same constructor prefix and allocation, exposed only to internal Rust producers.
/// # Safety
/// The current native thread supplies inherited scheduling metadata; body is non-unwinding and remains loaded.
pub unsafe fn create_named_rust(name: &[u16], stack_size: i64,
    body: Arc<dyn native_thread_abi::RustRun>) -> Construction {
    construct_body(name, stack_size, true, || Some(OwnedRun::Rust(body)))
}
/// Constructs a platform Runnable on the same unnamed Thread as the SDK constructor.
/// # Safety
/// The current Thread supplies initialized inherited metadata. The Runnable remains loaded
/// and its RustRun implementation obeys the existing non-unwinding contract.
#[cfg(native_framework_libcore)]
pub unsafe fn create_unnamed_rust(body: Arc<dyn native_thread_abi::RustRun>) -> Construction {
    construct_body(&[], 0, false, || Some(OwnedRun::Rust(body)))
}

unsafe fn construct_body(name: &[u16], stack_size: i64, configured_name: bool,
    body: impl FnOnce() -> Option<OwnedRun>) -> Construction {
    let mut name_units = Vec::new();
    if let Err(error) = name_units.try_reserve_exact(name.len()) {
        return construction_error(2, Some(&error));
    }
    name_units.extend_from_slice(name);
    let parent = &*current();
    let inherited = parent.metadata.lock().unwrap().clone().expect("parent Thread constructor");
    let thread = Thread {
        local_random: native_thread_abi::ThreadLocalRandomFields::new(),
        peer: Mutex::new(None),
        metadata: Mutex::new(Some(Metadata {
            name: Arc::from(name_units), configured_name,
            identity: Identity { id: next_id(), stack_size,
                priority: inherited.identity.priority },
        })),
        started: AtomicBool::new(false), body: Mutex::new(body().map(Arc::new)),
        start_lock: Mutex::new(()),
        uncaught_handler: Mutex::new(None),
        blocker: Mutex::new(BlockerState::default()), blocker_changed: Condvar::new(),
        park_blocker: AtomicU64::new(0),
        unparked_before_start: AtomicBool::new(false),
    };
    Construction::success(Arc::into_raw(Arc::new(thread)).cast())
}
#[no_mangle]
/// Construct a native thread handle; caller retains body ownership on failure.
/// # Safety
/// Non-null name is readable UTF-16; run is null or readable and obeys its ABI contract.
/// Current parent's constructor is complete, and the admitted path has no active inherited
/// provider context. Java classloader/AccessControlContext shapes are not retained.
pub unsafe extern "C" fn native_thread_create_named(name: *const u16, length: usize,
    stack_size: i64, run: *const Run, source: *const native_application_abi::Reference) -> Construction {
    if name.is_null() { return construction_error(1, None); }
    construct_sdk(std::slice::from_raw_parts(name, length), stack_size, true, run, source.as_ref())
}
#[no_mangle]
/// Construct an unnamed Native thread; its actual OS name is captured when it starts.
/// # Safety
/// Same caller/body/source preconditions as create_named. Body transfers only on success.
/// All producer and SDK readers must share this exact same-cohort signature.
pub unsafe extern "C" fn native_thread_create_unnamed(run: *const Run,
    source: *const native_application_abi::Reference) -> Construction {
    construct_sdk(&[], 0, false, run, source.as_ref())
}
/// Native thread diagnostic with its actual retained name and priority.
/// Java group membership is absent; no empty or fabricated group is appended.
/// # Safety
/// `thread` is retained/borrowed throughout and `emit` is synchronous and non-unwinding.
#[no_mangle]
pub unsafe extern "C" fn native_thread_to_string_utf16(thread: *const c_void,
    context: *mut c_void, emit: Name) -> bool {
    let Some(metadata) = (*thread.cast::<Thread>()).metadata.lock().unwrap().clone() else {
        return false;
    };
    let mut result = "Thread[".to_utf16_vec();
    result.extend_from_slice(&metadata.name);
    result.push(b',' as u16);
    result.extend(metadata.identity.priority.to_string().encode_utf16());
    result.push(b']' as u16);
    emit(context, result.as_ptr(), result.len());
    true
}
#[no_mangle]
/// Set scheduling metadata before this native thread is started.
/// # Safety
/// Same exclusive construction contract; priority is within original MIN..MAX (1..=10).
/// This is not a live-thread scheduling API and performs no native scheduling call.
pub unsafe extern "C" fn native_thread_set_unstarted_priority(thread: *const c_void, priority: i32) {
    let thread = &*thread.cast::<Thread>();
    assert!((1..=10).contains(&priority));
    assert!(!thread.is_alive() && !thread.started.load(Ordering::SeqCst));
    let _start = thread.start_lock.lock().unwrap();
    thread.metadata.lock().unwrap().as_mut().expect("Thread metadata").identity.priority = priority;
}
#[no_mangle]
/// Direct Thread.run, not start or a new thread/uncaught boundary.
/// # Safety
/// Borrow thread for the full invocation; caller owns any returned failure.
pub unsafe extern "C" fn native_thread_run(thread: *const c_void) -> UncaughtFailure {
    let object = &*thread.cast::<Thread>();
    let body = object.body.lock().unwrap().clone();
    body.as_deref().map_or_else(UncaughtFailure::success,
        |body| match body {
            OwnedRun::Sdk { body, .. } => (body.invoke)(body.context, thread),
            OwnedRun::Rust(body) => body.run(thread),
        })
}
#[no_mangle]
/// # Safety
/// thread is a live borrowed object, including when it has no nativePeer.
pub unsafe extern "C" fn native_thread_started(thread: *const c_void) -> bool {
    (*thread.cast::<Thread>()).started.load(Ordering::SeqCst)
}
#[no_mangle]
/// # Safety
/// thread is borrowed, output writable, and name accepts a temporary immutable UTF-16 view.
pub unsafe extern "C" fn native_thread_identity(thread: *const c_void, output: *mut Identity,
    context: *mut c_void, name: Name) -> bool {
    let metadata = (*thread.cast::<Thread>()).metadata.lock().unwrap().clone();
    if let Some(metadata) = metadata {
        *output = metadata.identity;
        name(context, metadata.name.as_ptr(), metadata.name.len());
        true
    } else { false }
}
#[no_mangle]
/// Retain an original Thread object.
/// # Safety
/// `thread` must be a live borrowed Thread ABI reference.
pub unsafe extern "C" fn native_thread_retain(thread: *const c_void) {
    Arc::increment_strong_count(thread as *const Thread);
}
#[no_mangle]
/// Release an owned Thread object reference.
/// # Safety
/// `thread` must denote one unconsumed owned reference from acquire/retain.
pub unsafe extern "C" fn native_thread_release(thread: *const c_void) {
    drop(Arc::from_raw(thread as *const Thread));
}
#[no_mangle]
/// Query the original nativePeer liveness gate.
/// # Safety
/// `thread` must remain a live ABI object reference during this call, even after its OS exit.
pub unsafe extern "C" fn native_thread_is_alive(thread: *const c_void) -> bool {
    (*(thread as *const Thread)).is_alive()
}
#[no_mangle]
/// Wait for completion of this actual OS thread.
/// # Safety
/// target is a borrowed live Thread object, retained for the entire wait (not necessarily an
/// alive native peer). Call from a running native thread. 0 success; 1 consumed interruption.
pub unsafe extern "C" fn native_thread_join(target: *const c_void) -> i32 {
    let thread = &*target.cast::<Thread>();
    thread.peer().map_or(0, |peer| native_thread_peer_join(peer.0, 0))
}

#[no_mangle]
/// Timed OS-thread completion; retains the original wall-clock relative-deadline behavior.
/// # Safety
/// Target is a borrowed live Thread object throughout the call.
pub unsafe extern "C" fn native_thread_join_millis(target: *const c_void, millis: i64) -> i32 {
    if millis < 0 { return 2; }
    let thread = &*target.cast::<Thread>();
    thread.peer().map_or(0, |peer| native_thread_peer_join(peer.0, millis))
}
#[no_mangle]
/// Query without clearing the original native interrupt flag.
/// # Safety
/// `thread` must remain a live ABI object reference during this call.
pub unsafe extern "C" fn native_thread_is_interrupted(thread: *const c_void) -> bool {
    (*(thread as *const Thread)).peer().map_or(false, |peer|
        native_thread_peer_is_interrupted(peer.0) != 0)
}
#[no_mangle]
/// Consume the current native thread's interrupt flag.
/// # Safety
/// Call on a running native thread, not from the post-invalidation termination hook.
pub unsafe extern "C" fn native_thread_interrupted() -> bool {
    native_thread_peer_interrupted() != 0
}

/// Current-thread LockSupport park/parkNanos. Blocker identity is borrowed until return.
/// # Safety
/// The blocker owner remains alive for the synchronous call; token is identity, not a pointer
/// the Thread owner may dereference. Current execution must not independently detach its peer.
#[no_mangle]
pub unsafe extern "C" fn native_thread_park(blocker: u64, timed: bool, nanos: i64) {
    if timed && nanos <= 0 { return; }
    let thread = &*current();
    thread.park_blocker.store(blocker, Ordering::SeqCst);
    native_thread_peer_park(if timed { nanos } else { 0 });
    thread.park_blocker.store(0, Ordering::SeqCst);
}
/// Original LockSupport.setCurrentBlocker, separate from the no-argument park operation.
/// # Safety
/// The current Thread is live. The token is diagnostic identity, not dereferenced here.
#[no_mangle]
pub unsafe extern "C" fn native_thread_set_current_park_blocker(blocker: u64) {
    (*current()).park_blocker.store(blocker, Ordering::SeqCst);
}
/// Original no-argument LockSupport.park; does not overwrite the condition's blocker.
/// # Safety
/// Called on a live current Thread that cannot detach during the call.
#[no_mangle]
pub unsafe extern "C" fn native_thread_park_unmarked() {
    native_thread_peer_park(0);
}
/// Original Unsafe_unpark: retain unparkedBeforeStart if there is no live native peer.
/// # Safety
/// Raw borrows a live original Thread object for this call (its native peer may be absent).
#[no_mangle]
pub unsafe extern "C" fn native_thread_unpark(raw: *const c_void) {
    let thread = &*raw.cast::<Thread>();
    // Serialize an absent-peer flag write with start's peer publication. This is the original
    // ThreadList check/flag interval; no callback or blocking park runs under this field lock.
    let peer = thread.peer.lock().unwrap();
    if peer.as_ref().map_or(true, |peer| native_thread_peer_unpark(peer.0) == 0) {
        thread.unparked_before_start.store(true, Ordering::SeqCst);
    }
}
/// Returns only an identity token, never a dereferenceable foreign owner pointer.
/// # Safety
/// Raw borrows a live original Thread object for this call.
#[no_mangle]
pub unsafe extern "C" fn native_thread_park_blocker(raw: *const c_void) -> u64 {
    (*raw.cast::<Thread>()).park_blocker.load(Ordering::SeqCst)
}
#[no_mangle]
/// Replace the volatile blocker under its original recursive blockerLock.
/// # Safety
/// `thread` is borrowed. A non-null blocker is readable and transfers its context ownership;
/// its callbacks must obey the cross-thread, reentrant, non-unwinding ABI contract.
pub unsafe extern "C" fn native_thread_blocked_on(thread: *const c_void, blocker: *const Blocker) {
    let thread = &*(thread as *const Thread);
    thread.replace_blocker(if blocker.is_null() { None } else { Some(Arc::new(OwnedBlocker(*blocker))) });
}
#[no_mangle]
/// Interrupt a target, preserving self exclusion and original callback/flag order.
/// # Safety
/// `target` remains borrowed during the call. The caller owns any non-null returned failure and
/// must release it using its originating owner's destructor.
pub unsafe extern "C" fn native_thread_interrupt(target: *const c_void) -> Failure {
    let thread = &*(target as *const Thread);
    if target != current().cast() {
        // Android's SecurityManager/checkAccess is absent; no permission check is bypassed.
        let _call = thread.blocker_call();
        let blocker = thread.blocker.lock().unwrap().value.clone();
        if let Some(blocker) = blocker {
            thread.interrupt0();
            return (blocker.0.invoke)(blocker.0.context, target);
        }
    }
    thread.interrupt0();
    Failure::success()
}
#[no_mangle]
/// Sleep on the actual current OS thread, with a monotonic deadline and interrupt wake.
/// # Safety
/// Call on a running native thread, not from the post-invalidation termination hook.
pub unsafe extern "C" fn native_thread_sleep(millis: i64, nanos: i32) -> i32 {
    if millis < 0 { return 2; }
    if nanos < 0 { return 3; }
    if nanos > 999999 { return 4; }
    if millis == 0 && nanos == 0 { return i32::from(native_thread_interrupted()); }
    let duration = if millis >= i64::MAX / 1_000_000 - 1 { i64::MAX }
        else { millis * 1_000_000 + i64::from(nanos) };
    native_thread_peer_sleep(duration)
}

/// ART java_lang_Thread.cc Thread_yield delegates directly to sched_yield.
#[no_mangle]
pub extern "C" fn native_thread_yield() {
    extern "C" { fn sched_yield() -> i32; }
    unsafe { sched_yield(); }
}
