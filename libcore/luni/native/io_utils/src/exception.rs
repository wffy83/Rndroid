// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IoBridge's original IOException objects, retained across its existing failure ABI.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
use native_errno_exception_message::ErrnoException;
use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::c_void;

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

pub(super) struct Captured {
    root: *mut c_void,
    readout: BorrowedException,
    message: Vec<u8>,
}
impl Captured {
    pub(super) fn new(description: Description, message: Vec<u8>, cause: Option<&ErrnoException>)
        -> Self {
        let cause = cause.map_or(Cause { context: std::ptr::null_mut(), release: None,
            describe: None, print_stack: None, readout: BorrowedException::UNAVAILABLE },
            ErrnoException::retained_cause);
        // All callers construct IoBridge's IOException family: IOException,
        // FileNotFoundException or InterruptedIOException. Declare the original
        // parent at this producer, rather than guessing it at an Android catch.
        let root = unsafe { caused::native_throwable_caused_create(
            description.with_catch_membership(CatchMembership::IOException),
            native_stack_trace_capture(), cause) };
        assert!(!root.is_null(), "IoBridge exception allocation");
        let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            // A FileNotFoundException path may contain arbitrary UTF-16. Its root projection
            // and printer preserve it; do not advertise a UTF-8-only describe operation.
            describe: None, print_stack: Some(caused::native_throwable_caused_print),
            leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
            get_cause: Some(caused::native_throwable_caused_get_cause),
            unknown_host: false, dead_system: false, runtime_exception: false,
            java_error: false, thread_death: false,
        } };
        Self { root, readout, message }
    }
    pub(super) fn errno(operation: &'static str, errno: i32) -> Self {
        let cause = ErrnoException::new(operation, errno);
        let message = cause.message();
        Self::new(Description::utf8("java.io.IOException", Some(&message)),
            message.into_bytes(), Some(&cause))
    }
    pub(super) fn interrupted(operation: &str) -> Self {
        let message = format!("{operation} interrupted");
        Self::new(Description::utf8("java.io.InterruptedIOException", Some(&message)),
            message.into_bytes(), None)
    }
    pub(super) fn readout(&self) -> *const c_void { (&self.readout as *const BorrowedException).cast() }
    pub(super) fn into_failure(self) -> native_block_guard_abi::Failure {
        let payload = Box::into_raw(Box::new(self));
        native_block_guard_abi::Failure { payload: payload.cast(), destroy: Some(destroy),
            describe: Some(describe), runtime_exception: 2,
            readout: unsafe { (*payload).readout() } }
    }
    #[cfg(not(native_framework_libcore))]
    pub(super) fn into_close_failure(self) -> native_thread_abi::Failure {
        native_thread_abi::Failure { payload: Box::into_raw(Box::new(self)).cast(),
            destroy: Some(destroy), describe: Some(describe) }
    }
}
impl Drop for Captured {
    fn drop(&mut self) { unsafe { caused::native_throwable_caused_release(self.root); } }
}
unsafe extern "C" fn destroy(payload: *mut c_void) { drop(Box::from_raw(payload.cast::<Captured>())); }
unsafe extern "C" fn describe(payload: *const c_void, output: *mut c_void,
    text: native_thread_abi::Text) {
    let value = &(*payload.cast::<Captured>()).message;
    text(output, value.as_ptr(), value.len());
}

/// # Safety
/// payload is a live failure returned specifically by IoBridge.closeAndSignalBlockedThreads.
/// The returned operations borrow that same failure; they have no independent ownership.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_close_exception_readout(payload: *const c_void)
    -> *const c_void {
    if payload.is_null() { std::ptr::null() } else { (*payload.cast::<Captured>()).readout() }
}
