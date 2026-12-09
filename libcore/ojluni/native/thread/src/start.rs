// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Native thread creation and run entry. The still-existing pending callers retain their
//! original failure protocol until the separate operation-result retirement closure.
use super::*;
use native_thread_abi::{StartResult, DispatchResult, OutputResult, PendingFailure};
use native_throwable_text_abi::Description;
use native_throwable_print_abi::leaf as throwable;

#[repr(C)]
struct NativeStartResult {
    error: i32,
    stack_size: u64,
    failure: *mut c_void,
}

extern "C" {
    fn native_thread_peer_create_bound(object: *mut c_void,
        terminated: unsafe extern "C" fn(*mut c_void),
        release: unsafe extern "C" fn(*mut c_void)) -> *mut c_void;
    fn native_thread_peer_start(peer: *mut c_void, stack: usize,
        run: unsafe extern "C" fn(*mut c_void), context: *mut c_void,
        failed: unsafe extern "C" fn(*mut c_void, *mut c_void, i32, u64) -> *mut c_void)
        -> NativeStartResult;
    fn native_thread_peer_start_error_message(error: i32, stack: u64, context: *mut c_void,
        report: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_thread_peer_abandon_unstarted(peer: *mut c_void);
}

unsafe fn discard(failure: Failure) {
    if !failure.payload.is_null() {
        failure.destroy.expect("original failure owner")(failure.payload);
    }
}

unsafe extern "C" fn created(object: *mut c_void) {
    // ART has already associated this constructed Thread with the child's TLS peer.
    // Do not attach a different Thread, move run onto a pool, or detach independently.
    native_thread_prepare_created_current();
    // Original ART CreateCallback applies a permit requested before start, after name/priority
    // setup and before run. The same field lock orders this with the unparker's absent-peer path.
    let should_unpark = {
        let thread = &*object.cast::<Thread>();
        let _peer = thread.peer.lock().unwrap();
        thread.unparked_before_start.load(Ordering::SeqCst)
    };
    if should_unpark { native_thread_unpark(object.cast_const()); }
    let mut failure = native_thread_run(object.cast_const());
    if !failure.error.payload.is_null() {
        // This stack carrier stays borrowed through synchronous handling. Only its owned
        // error lease transfers; the ART peer clears it before dispatch and releases it once.
        native_thread_abi::native_thread_peer_set_pending_failure(PendingFailure {
            context: (&mut failure as *mut UncaughtFailure).cast(), dispatch: dispatch_run,
            release: release_run, describe: None, readout: std::ptr::addr_of!(failure.readout),
            original_exception: std::ptr::null_mut(),
        });
        native_thread_abi::native_thread_peer_handle_pending_failure();
    }
    // Returning lets language TLS retire, then the existing pthread-key destructor publishes
    // completion and releases this same native control block and its real data owners.
}

unsafe extern "C" fn dispatch_run(context: *mut c_void, thread: *const c_void) {
    discard_dispatch(uncaught::native_thread_dispatch_uncaught(thread, context.cast::<UncaughtFailure>()));
}
unsafe extern "C" fn release_run(context: *mut c_void) {
    discard(std::ptr::read(&(*context.cast::<UncaughtFailure>()).error));
}
// ABI-INTEROP: Thread::HandleUncaughtExceptions
unsafe extern "C" fn release_owned(context: *mut c_void) {
    let failure = Box::from_raw(context.cast::<UncaughtFailure>());
    discard(failure.error);
}

/// Transfer a failure from an unmigrated entry to the existing peer pending slot.
/// Unlike created()'s synchronous stack borrow, this lease survives to its old completion.
/// # Safety
/// Called on the current OS thread with one owned non-null failure and live data owners.
/// The caller must still observe its existing error/cleanup boundary.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pend_uncaught(failure: UncaughtFailure) {
    // Until the existing pending callers migrate, they use this same native current-thread
    // record. There is no attachment phase or new failure field.
    let _current = &*current();
    let failure = Box::into_raw(Box::new(failure));
    native_thread_abi::native_thread_peer_set_pending_failure(PendingFailure {
        context: failure.cast(), dispatch: dispatch_run, release: release_owned, describe: None,
        readout: std::ptr::addr_of!((*failure).readout),
        original_exception: std::ptr::null_mut(),
    });
}

unsafe fn leaf_describer(leaf: *const c_void)
    -> Option<unsafe extern "C" fn(*const c_void, *mut c_void, native_thread_abi::Text)> {
    if (*throwable::native_throwable_leaf_view(leaf).description).code() == 0 {
        Some(throwable::native_throwable_leaf_describe_utf8)
    } else { None }
}

// Used at the pre-handler catch and the still-existing pending catch. Both independently
// owned primary/suppressed output payloads retire at that original completion boundary.
pub(super) unsafe fn discard_dispatch(result: DispatchResult) {
    match result {
        DispatchResult::Handler(failure) => discard(failure),
        DispatchResult::Output(OutputResult::Format(failure)) => {
            if !failure.payload.is_null() {
                failure.destroy.expect("format failure owner")(failure.payload);
            }
        }
        DispatchResult::Output(OutputResult::Print(result)) => {
            for failure in [result.primary.output.failure, result.suppressed.output.failure] {
                if !failure.payload.is_null() {
                    failure.destroy.expect("output failure owner")(failure.payload);
                }
            }
        }
        DispatchResult::Output(_) | DispatchResult::PrefixAllocation => {}
    }
}

fn result(code: i32) -> StartResult {
    debug_assert!(code == 1 || code == 4);
    unsafe { StartResult::from_owned_failure(code, 0, 0, capture_failure(code, 0, 0, true)) }
}

unsafe fn capture_failure(code: i32, native_error: i32, stack_size: u64, capture: bool) -> *mut c_void {
    // Throwable constructors fill the stack before assigning their detail message. Retain
    // the raw Native capture (including unwinder error status), never synthesize Java frames.
    let trace = if capture { native_thread_abi::native_stack_trace_capture() } else { std::ptr::null_mut() };
    let description = describe_failure(code, native_error, stack_size);
    // Transfer the actual capture and message to their original shared Throwable owner.
    // Thread retains only the error reference and its start-specific status/errno/stack size.
    throwable::native_throwable_leaf_create(description, trace)
}

/// Original Thread/nativeCreate failure type and message, retaining null vs empty message.
/// # Safety
/// result borrows a result produced by the original Thread.start boundary. Returns a copy of
/// the saved original description, not a fresh query of errno, runtime flags or the producer.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start_description(result: *const StartResult) -> Description {
    let failure = (*result).failure_handle();
    if failure.is_null() { Description::failed(1) }
        else { (*throwable::native_throwable_leaf_view(failure).description).duplicate() }
}

unsafe fn describe_failure(code: i32, native_error: i32, stack_size: u64) -> Description {
    match code {
        1 => Description::utf8("java.lang.IllegalThreadStateException", None),
        4 => Description::utf8("java.lang.InternalError", Some("Cannot create threads in zygote")),
        5 => {
            unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
                let message = std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
                    .expect("original native pthread message UTF-8");
                *context.cast::<Description>() = Description::utf8("java.lang.OutOfMemoryError", Some(message));
            }
            let mut description = Description::failed(1);
            native_thread_peer_start_error_message(native_error, stack_size,
                (&mut description as *mut Description).cast(), receive);
            description
        }
        _ => Description::failed(1),
    }
}

/// # Safety
/// result borrows an original start outcome; output is writable. True transfers one original
/// error reference; caller releases it at its actual catch/Thread termination boundary.
/// False means no original error source. A present lease can still have unavailable diagnostic
/// data: its printer returns that typed failure, never a synthesized or successful empty stack.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start_uncaught(result: *const StartResult,
    output: *mut UncaughtFailure) -> bool {
    let result = &*result;
    if !matches!(result.code, 1 | 4 | 5) { return false; }
    let failure = result.failure_handle();
    uncaught_leaf(failure, result.code == 1, matches!(result.code, 4 | 5), output)
}
/// # Safety
/// Borrow a genuine original constructor result; returned description is an independent copy.
#[no_mangle]
pub unsafe extern "C" fn native_thread_construction_description(result: *const Construction)
    -> Description {
    let failure = (*result).failure_handle();
    if failure.is_null() { Description::failed(1) }
        else { (*throwable::native_throwable_leaf_view(failure).description).duplicate() }
}
/// # Safety
/// Borrow the original constructor result and writable output. True transfers an independent
/// error lease, not the result's reference. No replacement-worker/factory recapture is allowed.
#[no_mangle]
pub unsafe extern "C" fn native_thread_construction_uncaught(result: *const Construction,
    output: *mut UncaughtFailure) -> bool {
    if !matches!((*result).code, 1..=3) { return false; }
    uncaught_leaf((*result).failure_handle(), matches!((*result).code, 1 | 3), (*result).code == 2, output)
}
unsafe fn leaf_readout(failure: *const c_void, runtime_exception: bool, java_error: bool)
    -> native_throwable_print_abi::BorrowedException {
    native_throwable_print_abi::BorrowedException { context: failure,
        operations: native_throwable_print_abi::LocalExceptionReadout { print_no_args: None,
            describe: leaf_describer(failure), print_stack: Some(throwable::native_throwable_leaf_print),
            leaf_view: Some(throwable::native_throwable_leaf_view), java_error, thread_death: false,
            root_view: None, get_cause: None, unknown_host: false, dead_system: false,
            runtime_exception } }
}
unsafe fn uncaught_leaf(failure: *mut c_void, runtime_exception: bool, java_error: bool,
    output: *mut UncaughtFailure) -> bool {
    if failure.is_null() { return false; }
    native_thread_start_failure_retain(failure);
    output.write(UncaughtFailure {
        error: Failure { payload: failure, destroy: Some(native_thread_start_failure_release),
            describe: leaf_describer(failure) },
        thread_death: false, print_stack: Some(throwable::native_throwable_leaf_print),
        readout: leaf_readout(failure, runtime_exception, java_error),
    });
    true
}

/// # Safety
/// failure is a live shared Throwable reference supplied by this original start producer.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start_failure_retain(failure: *mut c_void) {
    throwable::native_throwable_leaf_retain(failure);
}
/// # Safety
/// Releases exactly one owned reference; any borrowed views must remain within another live ref.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start_failure_release(failure: *mut c_void) {
    throwable::native_throwable_leaf_release(failure);
}
/// # Safety
/// result stays live through all accesses to the returned immutable borrowed capture.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start_failure_trace(result: *const StartResult) -> *const c_void {
    let failure = (*result).failure_handle();
    if failure.is_null() { std::ptr::null() } else { throwable::native_throwable_leaf_view(failure).trace }
}

unsafe extern "C" fn failed_native_create(object: *mut c_void, peer: *mut c_void,
    native_error: i32, stack_size: u64) -> *mut c_void {
    // Original nativeCreate failure: delete association/clear nativePeer before constructing
    // the exception, while the native creating frame is still on this thread's stack.
    let object = &*object.cast::<Thread>();
    let published = object.peer.lock().unwrap().take();
    drop(published);
    native_thread_peer_abandon_unstarted(peer);
    capture_failure(5, native_error, stack_size, true)
}

/// # Safety
/// raw borrows a fully constructed Thread for the full call. Its creator context/body obey
/// the original Thread ABI. No main/external-attachment bootstrap uses this ordinary start.
#[no_mangle]
pub unsafe extern "C" fn native_thread_start(raw: *const c_void) -> StartResult {
    let object = &*raw.cast::<Thread>();
    let _start = object.start_lock.lock().unwrap();
    if object.started.load(Ordering::SeqCst) { return result(1); }
    let outcome = if native_thread_creation_forbidden() {
        result(4)
    } else {
        let stack = object.metadata.lock().unwrap().as_ref()
            .expect("constructed Thread metadata").identity.stack_size as usize;
        Arc::increment_strong_count(raw.cast::<Thread>());
        let peer = Peer(native_thread_peer_create_bound(raw.cast_mut(), terminated, release_object));
        // Keep an independent local peer reference: the child can finish before start returns.
        *object.peer.lock().unwrap() = Some(peer.clone());
        let started = native_thread_peer_start(peer.0, stack, created, raw.cast_mut(), failed_native_create);
        if started.error == 0 {
            object.started.store(true, Ordering::SeqCst);
            StartResult::success(started.stack_size)
        } else {
            StartResult::from_owned_failure(5, started.error, started.stack_size, started.failure)
        }
    };
    outcome
}
