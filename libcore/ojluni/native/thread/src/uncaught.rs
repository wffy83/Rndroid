// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Thread's original volatile pre/default/per-thread handler fields and dispatch order.
use super::*;
use native_thread_abi::{UncaughtHandler, UncaughtHandlerReference, DispatchResult};

pub(super) struct OwnedHandler {
    handler: UncaughtHandler,
    _source: Option<native_application_abi::Reference>,
}
unsafe impl Send for OwnedHandler {}
unsafe impl Sync for OwnedHandler {}
impl Drop for OwnedHandler {
    fn drop(&mut self) {
        // This release can be the last APP callback; resident source retires afterwards.
        unsafe { (self.handler.release)(self.handler.context); }
    }
}
impl OwnedHandler {
    unsafe fn invoke(&self, thread: *const c_void, failure: *const UncaughtFailure) -> DispatchResult {
        (self.handler.invoke)(self.handler.context, thread, failure)
    }
}
static PRE_HANDLER: Mutex<Option<Arc<OwnedHandler>>> = Mutex::new(None);
static DEFAULT_HANDLER: Mutex<Option<Arc<OwnedHandler>>> = Mutex::new(None);

unsafe fn replace(field: &Mutex<Option<Arc<OwnedHandler>>>, handler: *const UncaughtHandler,
    source: Option<&native_application_abi::Reference>) {
    let replacement = handler.as_ref().copied().map(|handler|
        Arc::new(OwnedHandler { handler, _source: source.cloned() }));
    let previous = std::mem::replace(&mut *field.lock().unwrap(), replacement);
    // Release may reenter registration. Never retain a short Rust field lock across it.
    drop(previous);
}

/// # Safety
/// Non-null handler transfers one context reference satisfying the handler ABI; null clears.
/// source is borrowed and independently retained through invoke and final release RETURN.
// API: M:java.lang.Thread#setUncaughtExceptionPreHandler(java.lang.Thread.UncaughtExceptionHandler)
#[no_mangle]
pub unsafe extern "C" fn native_thread_set_uncaught_pre_handler(handler: *const UncaughtHandler,
    source: *const native_application_abi::Reference) {
    replace(&PRE_HANDLER, handler, source.as_ref());
}
// API: M:java.lang.Thread#getUncaughtExceptionPreHandler()
unsafe extern "C" fn retain_handler(lease: *const c_void) {
    Arc::increment_strong_count(lease.cast::<OwnedHandler>());
}
// API: M:java.lang.Thread#getUncaughtExceptionPreHandler()
unsafe extern "C" fn release_handler(lease: *const c_void) {
    drop(Arc::from_raw(lease.cast::<OwnedHandler>()));
}
// API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable)
unsafe extern "C" fn invoke_handler(lease: *const c_void, thread: *const c_void,
    failure: *const UncaughtFailure) -> DispatchResult {
    (*lease.cast::<OwnedHandler>()).invoke(thread, failure)
}
/// # Safety
/// output is an uninitialized writable slot. Absence does not write it. The
/// returned owner lease retains the SAME handler, not a raw callback copy.
// API: M:java.lang.Thread#getUncaughtExceptionPreHandler()
#[no_mangle]
pub unsafe extern "C" fn native_thread_get_uncaught_pre_handler(
    output: *mut UncaughtHandlerReference) -> bool {
    let selected = PRE_HANDLER.lock().unwrap().clone();
    match selected {
        None => false,
        Some(handler) => {
            let original = handler.handler;
            output.write(UncaughtHandlerReference { lease: Arc::into_raw(handler).cast(),
                retain: retain_handler, release: release_handler, invoke: invoke_handler,
                original });
            true
        }
    }
}
/// # Safety
/// Same context transfer contract as the pre-handler setter.
// API: M:java.lang.Thread#setDefaultUncaughtExceptionHandler(java.lang.Thread.UncaughtExceptionHandler)
#[no_mangle]
pub unsafe extern "C" fn native_thread_set_default_uncaught_handler(handler: *const UncaughtHandler) {
    replace(&DEFAULT_HANDLER, handler, None);
}
/// # Safety
/// report borrows the selected handler's immutable UTF-16 type name during this synchronous
/// callback. It cannot unwind. Handler release and report both execute outside the field lock.
#[no_mangle]
pub unsafe extern "C" fn native_thread_default_uncaught_handler_name(context: *mut c_void,
    report: Name) -> bool {
    let selected = DEFAULT_HANDLER.lock().unwrap().clone();
    match selected {
        None => false,
        Some(handler) => {
            report(context, handler.handler.class_name, handler.handler.class_name_length);
            true
        }
    }
}
/// # Safety
/// thread is borrowed live; handler follows the same transfer contract. No Thread.this lock:
/// original setUncaughtExceptionHandler is not synchronized on the Thread object.
// API: M:java.lang.Thread#setUncaughtExceptionHandler(java.lang.Thread.UncaughtExceptionHandler)
#[no_mangle]
pub unsafe extern "C" fn native_thread_set_uncaught_handler(thread: *const c_void,
    handler: *const UncaughtHandler, source: *const native_application_abi::Reference) {
    replace(&(*thread.cast::<Thread>()).uncaught_handler, handler, source.as_ref());
}


/// # Safety
/// Thread is constructed and retained; failure borrows a non-null original owned error.
/// Any secondary result transfers to the caller. Dispatch itself does not terminate the peer.
#[no_mangle]
pub unsafe extern "C" fn native_thread_dispatch_uncaught(thread: *const c_void,
    failure: *const UncaughtFailure) -> DispatchResult {
    let initial = PRE_HANDLER.lock().unwrap().clone();
    if let Some(handler) = &initial {
        let secondary = handler.invoke(thread, failure);
        // Original catch(RuntimeException | Error), not a replacement for the original error.
        secondary.release();
    }
    // Read AFTER pre-handler: it can replace the per-thread/default handler while running.
    let object = &*thread.cast::<Thread>();
    let handler = object.uncaught_handler.lock().unwrap().clone();
    match handler {
        Some(handler) => handler.invoke(thread, failure),
        None => {
            let handler = DEFAULT_HANDLER.lock().unwrap().clone();
            if let Some(handler) = handler { handler.invoke(thread, failure) }
            // Keep the existing producer fact until its separate error-shape migration.
            // It suppresses only the final stderr fallback, never an actual registered handler.
            else if (*failure).thread_death { DispatchResult::Handler(Failure::success()) }
            else { super::report::unhandled(thread, failure) }
        },
    }
}
