// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Typed reference to the original Handler runtime failure owner.
use std::{ffi::c_void, fmt, ptr::NonNull, sync::Arc};

type Describe = unsafe extern "C" fn(*mut c_void, *mut usize) -> *const u8;
type Release = unsafe extern "C" fn(*mut c_void);

extern "C" {
    fn native_handler_runtime_failure_create(
        context: *mut c_void,
        describe: Describe,
        release: Release,
    ) -> *mut c_void;
    fn native_handler_runtime_failure_clone(error: *const c_void) -> *mut c_void;
    fn native_handler_runtime_failure_from_uncaught(
        error: *const native_thread_abi::UncaughtFailure,
    ) -> *mut c_void;
    // A valid borrowed error ALWAYS writes an owned output. The bool is only
    // existing structured-diagnostic availability, never output initialization.
    fn native_handler_runtime_failure_uncaught(
        error: *const c_void,
        output: *mut native_thread_abi::UncaughtFailure,
    ) -> bool;
    fn native_handler_runtime_failure_future_completion(
        error: *const c_void,
    ) -> native_future_task_abi::Completion;
    fn native_handler_runtime_failure_release(error: *mut c_void);
    fn native_handler_runtime_same_failure(a: *const c_void, b: *const c_void) -> bool;
    fn native_handler_runtime_failure_describe(
        error: *const c_void,
        buffer: *mut u8,
        capacity: usize,
    ) -> usize;
}

struct CapturedError {
    // Retain the original cause and its owner resources, not just the formatted description.
    _cause: Box<dyn std::error::Error + Send + Sync>,
    description: String,
}
unsafe extern "C" fn describe_error(context: *mut c_void, len: *mut usize) -> *const u8 {
    let capture = &*context.cast::<CapturedError>();
    len.write(capture.description.len());
    capture.description.as_ptr()
}
unsafe extern "C" fn release_error(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CapturedError>()));
}
struct RemoteFailure(NonNull<c_void>);
unsafe impl Send for RemoteFailure {}
unsafe impl Sync for RemoteFailure {}
impl Drop for RemoteFailure {
    fn drop(&mut self) {
        unsafe { native_handler_runtime_failure_release(self.0.as_ptr()) };
    }
}
/// An owned failure in the shared Runtime; no error vtable or allocator crosses the C boundary.
#[derive(Clone)]
pub struct CallbackFailure(Arc<RemoteFailure>);
impl CallbackFailure {
    /// Adopts an owned shared Runtime failure returned across a narrow owner C ABI.
    /// # Safety
    /// pointer must be a non-null owned Runtime failure handle.
    pub unsafe fn from_owned_handle(pointer: *mut c_void) -> Self {
        Self::from_raw(pointer)
    }
    /// Retains the same producer-owned Runtime failure without recapturing its Throwable.
    /// # Safety
    /// pointer is a live borrowed Runtime failure. Its original owner remains retained
    /// until this synchronous retain returns; the result owns its independent lease.
    pub unsafe fn from_borrowed_handle(pointer: *const c_void) -> Self {
        Self::from_raw(native_handler_runtime_failure_clone(pointer))
    }
    /// Transfers an owned reference without exposing the allocating owner's error layout.
    pub fn into_owned_handle(self) -> *mut c_void {
        unsafe { native_handler_runtime_failure_clone(self.0 .0.as_ptr()) }
    }
    /// Borrows the canonical owner failure for same-platform Rust operations. The caller
    /// keeps this reference alive; no ownership or destructor function is transferred.
    pub fn borrowed_native_handle(&self) -> *const c_void {
        self.0 .0.as_ptr()
    }
    /// Captures the original owner's failure. Its resources live until the last Runtime reference.
    pub fn new(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::from_boxed(Box::new(error))
    }
    /// Retains an already-erased owner failure without losing its cause across the C ABI.
    #[cold]
    #[inline(never)]
    pub fn from_boxed(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        let capture = Box::new(CapturedError {
            description: error.to_string(),
            _cause: error,
        });
        unsafe {
            Self::from_raw(native_handler_runtime_failure_create(
                Box::into_raw(capture).cast(),
                describe_error,
                release_error,
            ))
        }
    }
    /// Carries the original producer's captured exception through the shared Handler owner.
    /// # Safety
    /// Transfers one non-null UncaughtFailure with its original destroy/print operations.
    /// Payload readout supports concurrent invocation; owner code stays loaded until release.
    pub unsafe fn from_uncaught(error: native_thread_abi::UncaughtFailure) -> Self {
        Self::from_raw(native_handler_runtime_failure_from_uncaught(&error))
    }
    /// Acquires an independent exception lease for Thread dispatch. No new capture or class
    /// inference occurs; opaque producers remain None rather than receiving a fabricated stack.
    pub fn uncaught(&self) -> Option<native_thread_abi::UncaughtFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let structured = unsafe {
            native_handler_runtime_failure_uncaught(self.0 .0.as_ptr(), output.as_mut_ptr())
        };
        // Valid owner calls initialize both outcomes. This capability query
        // deliberately returns no opaque view, so release that owned projection.
        let output = unsafe { output.assume_init() };
        if structured {
            Some(output)
        } else {
            unsafe {
                output.error.destroy.expect("owned Runtime error release")(output.error.payload);
            }
            None
        }
    }
    /// Transfers this same error to its actual failure endpoint, including an
    /// opaque Rust error. Missing stack/readout stays unavailable; the existing
    /// owning payload and Display are retained without another error or capture.
    pub fn into_uncaught(self) -> native_thread_abi::UncaughtFailure {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            // This bool is a diagnostic-capability fact, not call success.
            native_handler_runtime_failure_uncaught(self.0 .0.as_ptr(), output.as_mut_ptr());
            output.assume_init()
        }
    }
    /// Transfers this task failure into FutureTask's exceptional outcome, preserving the
    /// original cause, readout and lifetime. Missing producer readout remains unsupported;
    /// no new class, stack or successful result is fabricated for an opaque Native failure.
    pub fn into_future_completion(self) -> native_future_task_abi::Completion {
        unsafe { native_handler_runtime_failure_future_completion(self.0 .0.as_ptr()) }
    }
    unsafe fn from_raw(pointer: *mut c_void) -> Self {
        let failure = NonNull::new(pointer).expect("Runtime returned an owned failure");
        Self(Arc::new(RemoteFailure(failure)))
    }
}
impl PartialEq for CallbackFailure {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_handler_runtime_same_failure(self.0 .0.as_ptr(), other.0 .0.as_ptr()) }
    }
}
impl Eq for CallbackFailure {}
impl fmt::Display for CallbackFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = unsafe {
            native_handler_runtime_failure_describe(self.0 .0.as_ptr(), std::ptr::null_mut(), 0)
        };
        let mut bytes = vec![0; len];
        unsafe {
            native_handler_runtime_failure_describe(self.0 .0.as_ptr(), bytes.as_mut_ptr(), len)
        };
        f.write_str(std::str::from_utf8(&bytes).expect("Runtime error description is UTF-8"))
    }
}
impl fmt::Debug for CallbackFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for CallbackFailure {}
