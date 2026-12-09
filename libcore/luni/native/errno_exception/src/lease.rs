// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original `android.system.ErrnoException` leaf for a failed Os or BpfMap operation.
//! Message construction and retained Throwable stack remain in their existing libcore owners.

#[cfg(native_framework_libcore)]
use crate::native_throwable_text::leaf;
#[cfg(not(native_framework_libcore))]
use native_throwable_print_abi::leaf;
use native_throwable_print_abi::{BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, fmt, ptr::NonNull};

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

/// One immutable ErrnoException, created at the syscall failure site, not at its log consumer.
pub struct ErrnoException {
    operation: &'static str,
    errno: i32,
    root: NonNull<c_void>,
}

// The shared Throwable leaf is an Arc of immutable description and retained NativeTrace;
// its trace formatter serializes lazy data, and retain/release are atomic.
unsafe impl Send for ErrnoException {}
unsafe impl Sync for ErrnoException {}

impl ErrnoException {
    /// Captures the original stack before the later catch calls getMessage or toString.
    pub fn new(operation: &'static str, errno: i32) -> Self {
        let trace = unsafe { native_stack_trace_capture() };
        let message = super::message(operation, errno);
        let root = unsafe { leaf::native_throwable_leaf_create(
            Description::utf8("android.system.ErrnoException", Some(&message)), trace) };
        Self { operation, errno, root: NonNull::new(root).expect("Throwable leaf creation") }
    }

    /// The original failed operation supplied by libcore Os or BpfMap.
    pub fn operation(&self) -> &'static str { self.operation }
    /// Positive Linux errno used by the caller's original catch classification.
    pub fn errno(&self) -> i32 { self.errno }
    /// ErrnoException.getMessage invokes the shared OsConstants/Libcore.os formatter.
    pub fn message(&self) -> String { super::message(self.operation, self.errno) }

    /// Synchronously lends this exact Throwable's immutable print operations.
    pub fn with_readout<R>(&self, print: impl FnOnce(BorrowedException) -> R) -> R {
        print(BorrowedException { context: self.root.as_ptr(), operations: LocalExceptionReadout { print_no_args: None,
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
            get_cause: None, unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: false, java_error: false,
        } })
    }

    /// Retains a separate reference for Log.wtf(tag, message, this) to consume as its cause.
    pub fn retained_cause(&self) -> Cause {
        unsafe { leaf::native_throwable_leaf_retain(self.root.as_ptr()); }
        self.with_readout(|readout| Cause {
            context: self.root.as_ptr(), release: Some(leaf::native_throwable_leaf_release),
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print), readout,
        })
    }

    /// Original rethrowAsIOException: getMessage, new IOException, then the SAME
    /// ErrnoException as cause. Constructor failures are not recategorized as IO.
    #[cfg(target_os = "android")]
    pub fn rethrow_as_io(&self) -> native_block_guard_abi::Failure {
        use native_throwable_reference_sdk as reference;
        let message = self.message();
        let mut units = Vec::new();
        if units.try_reserve_exact(message.len()).is_err() {
            return match reference::out_of_memory() {
                Ok(error) => error.into_original(),
                Err(error) => error.into_original(),
            };
        }
        units.extend(message.encode_utf16());
        match reference::io_message_cause(Some(&units), self.retained_cause()) {
            Ok(error) => error.into_original(),
            Err(error) => error.into_original(),
        }
    }
}

impl Clone for ErrnoException {
    fn clone(&self) -> Self {
        unsafe { leaf::native_throwable_leaf_retain(self.root.as_ptr()); }
        Self { operation: self.operation, errno: self.errno, root: self.root }
    }
}

impl Drop for ErrnoException {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.root.as_ptr()); } }
}

impl fmt::Display for ErrnoException {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "android.system.ErrnoException: {}", self.message())
    }
}
impl fmt::Debug for ErrnoException {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ErrnoException").field("operation", &self.operation)
            .field("errno", &self.errno).finish_non_exhaustive()
    }
}
impl std::error::Error for ErrnoException {}
