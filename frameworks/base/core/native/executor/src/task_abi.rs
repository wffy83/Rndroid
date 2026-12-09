// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow AsyncTask subclass callbacks. The shared owner retains the original task state.
#![allow(missing_docs)]
pub use native_future_task_abi::{Completion, Failure, Run, UncaughtFailure, Value};
#[allow(unused_imports)] // Public ABI aliases are also used by separately selected consumers.
pub use native_throwable_print_abi::{CallResult as ExceptionPrintResult, FormatCode as ExceptionFormatCode,
    PrintStreamOrWriter as ExceptionPrintTarget};
use std::ffi::c_void;
/// One subclass reference; context is immutable Send+Sync, retained until the last task/message
/// reference is released. Callbacks must not unwind; post returns its original thrown object.
#[repr(C)]
pub struct Work {
    pub context: *mut c_void,
    pub background: unsafe extern "C" fn(*mut c_void) -> Completion,
    pub post: unsafe extern "C" fn(*mut c_void, *const Value) -> UncaughtFailure,
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Optional original component/image reference, borrowed only during construction.
    /// The resident Task clones it before any callback, including release on rejection.
    pub source: *const native_application_abi::Reference,
}
/// Actual subclass virtual callbacks for the public AsyncTask constructor/execute
/// consumer. Object is one owned APP subclass reference, not another executor.
#[repr(C)]
pub struct ParameterizedWork {
    pub object: native_application_abi::Reference,
    pub background: unsafe extern "C" fn(*const c_void, *const Value) -> Completion,
    pub post: unsafe extern "C" fn(*const c_void, *const Value) -> UncaughtFailure,
    /// Borrowed only at construction; retained in resident Task before subclass release.
    pub source: *const native_application_abi::Reference,
}
extern "C" {
    // Consumes Work on all paths. Null context in the returned Run means no main Looper.
    #[allow(dead_code)] // The owner defines this entry; only the stateless client imports it.
    pub fn native_async_task_for_executor(work: Work) -> Run;
}
