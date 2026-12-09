// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Lifetime-only transport of an original producer exception.
use native_future_task_abi::UncaughtFailure;
use std::ffi::c_void;

mod lease {
    use super::{c_void, UncaughtFailure};
    use native_future_task_abi::Failure;
    use native_throwable_print_abi::{CallResult, PrintStreamOrWriter};
    use std::sync::Arc;

    struct Lease(UncaughtFailure);
    unsafe impl Send for Lease {}
    unsafe impl Sync for Lease {}
    impl Drop for Lease { fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("original exception release")(self.0.error.payload);
    } } }
    unsafe extern "C" fn release(context: *mut c_void) { drop(Arc::from_raw(context.cast::<Lease>())); }
    unsafe extern "C" fn describe(raw: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let source = &(*raw.cast::<Lease>()).0;
        source.error.describe.expect("original description")(source.error.payload, output, emit);
    }
    unsafe extern "C" fn print(raw: *const c_void, target: *const PrintStreamOrWriter) -> CallResult {
        let source = &(*raw.cast::<Lease>()).0;
        source.print_stack.expect("original print")(source.error.payload, target)
    }
    /// Retains original Throwable identity, capture, cause and printing operations.
    #[derive(Clone)]
    pub struct ExecutorException(Arc<Lease>);
    impl ExecutorException {
        /// # Safety
        /// Transfers one immutable, thread-safe original exception reference and resident callbacks.
        pub unsafe fn from_owned(source: UncaughtFailure) -> Self {
            assert!(!source.error.payload.is_null()); Self(Arc::new(Lease(source)))
        }
        /// Transfers a new lease without recapturing or copying the original Throwable.
        pub fn into_uncaught(self) -> UncaughtFailure {
            let source = &self.0.0;
            let (thread_death, readout) = (source.thread_death, source.readout);
            let (has_describe, has_print) = (source.error.describe.is_some(), source.print_stack.is_some());
            let payload = Arc::into_raw(self.0).cast_mut().cast();
            UncaughtFailure { error: Failure { payload, destroy: Some(release),
                describe: if has_describe { Some(describe) } else { None } }, thread_death,
                print_stack: if has_print { Some(print) } else { None }, readout }
        }
    }
    impl PartialEq for ExecutorException { fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) } }
    impl Eq for ExecutorException {}
    impl std::fmt::Display for ExecutorException {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            unsafe extern "C" fn append(output: *mut c_void, bytes: *const u8, len: usize) {
                (*output.cast::<String>()).push_str(&String::from_utf8_lossy(std::slice::from_raw_parts(bytes, len)));
            }
            let source = &self.0.0;
            let mut output = String::new();
            if let Some(describe) = source.error.describe { unsafe {
                describe(source.error.payload, (&mut output as *mut String).cast(), append);
            } } else { output.push_str("original Executor exception (description unavailable)"); }
            f.write_str(&output)
        }
    }
    impl std::fmt::Debug for ExecutorException {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, f) }
    }
    impl std::error::Error for ExecutorException {}
}
pub use lease::ExecutorException;

// Only a caught Native host panic uses this diagnostic. Original Android failures retain their producer.
pub(super) fn host_panic() -> UncaughtFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    unsafe {
        let description = native_throwable_text_abi::Description::utf8("java.lang.RuntimeException",
            Some("Native Runnable panicked (not an Android API exception)"));
        let complete = description.code() == 0;
        let payload = leaf::native_throwable_leaf_create(description, native_stack_trace_capture());
        let describe = if complete { Some(leaf::native_throwable_leaf_describe_utf8 as native_throwable_text_abi::Describe) } else { None };
        UncaughtFailure { error: native_future_task_abi::Failure { payload, describe,
            destroy: Some(leaf::native_throwable_leaf_release) }, thread_death: false,
            print_stack: Some(leaf::native_throwable_leaf_print),
            readout: BorrowedException { context: payload, operations: LocalExceptionReadout { print_no_args: None,
                describe, print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
                root_view: None, get_cause: None, unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: true } } }
    }
}
