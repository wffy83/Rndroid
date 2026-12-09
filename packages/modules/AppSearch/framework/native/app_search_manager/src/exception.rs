// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original checked AppSearchException fields, superclass and typed result-code
//! conversion. The module's original dylib loading root protects its operations.
use crate::Exceptional;
use native_throwable_print_abi::{caused, leaf, BorrowedException, Cause, LocalExceptionReadout,
    PrintStreamOrWriter, CallResult};
use native_throwable_reference_sdk::{Throwable, ThrowableReference};
use native_throwable_text_abi::{CatchMembership, Description};
use std::{ffi::c_void, sync::Arc};
use native_handler_runtime::CallbackFailure;

extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_stack_trace_release(trace: *mut c_void);
}
struct Fields { result_code: i32, superclass: Throwable }
/// The actual original checked exception, not a native diagnostic of that name.
#[derive(Clone)]
pub struct AppSearchException(Arc<Fields>);
impl AppSearchException {
    /// Original Exception(message,cause) first, followed by mResultCode assignment.
    pub fn new(result_code: i32, message: Option<&[u16]>, cause: Option<Exceptional>)
        -> Result<Self, CallbackFailure> {
        let trace = unsafe { native_stack_trace_capture() };
        if trace.is_null() { return Err(native_throwable_sdk::out_of_memory_failure()); }
        let description = Description::utf16("android.app.appsearch.exceptions.AppSearchException", message)
            .with_catch_membership(CatchMembership::AppSearch);
        if description.code() != 0 {
            drop(description);
            unsafe { native_stack_trace_release(trace); }
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        let cause = cause.map_or(Cause { context: std::ptr::null_mut(), release: None,
            describe: None, print_stack: None, readout: BorrowedException::UNAVAILABLE },
            |cause| cause.retained_cause());
        let data = unsafe { caused::native_throwable_caused_create(description, trace, cause) };
        let operations = LocalExceptionReadout { print_no_args: None, describe: None,
            print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
            root_view: Some(caused::native_throwable_caused_root_view),
            get_cause: Some(caused::native_throwable_caused_get_cause),
            unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: false, java_error: false };
        let superclass = unsafe { Throwable::from_reference(ThrowableReference { data,
            retain: caused::native_throwable_caused_retain, release: caused::native_throwable_caused_release,
            readout: BorrowedException { context: data, operations } }) };
        Ok(Self(Arc::new(Fields { result_code, superclass })))
    }
    /// Original getResultCode on the same exception allocation.
    pub fn result_code(&self) -> i32 { self.0.result_code }
    /// An escaping Throwable reference retains both this class's result code
    /// and the same superclass. It never copies the Throwable/stack/cause.
    pub fn exceptional(&self) -> Exceptional {
        // Actual public AppSearchException object lease, including its subclass
        // result code after erasure to the Throwable API. Not an internal RPC.
        // API: C:android.app.appsearch.exceptions.AppSearchException#<init>(int,String,Throwable)
        unsafe extern "C" fn retain(data: *mut c_void) { Arc::increment_strong_count(data.cast::<Fields>()); }
        // API: C:android.app.appsearch.exceptions.AppSearchException#<init>(int,String,Throwable)
        unsafe extern "C" fn release(data: *mut c_void) { drop(Arc::from_raw(data.cast::<Fields>())); }
        let data = Arc::into_raw(Arc::clone(&self.0)).cast_mut().cast();
        let superclass = self.0.superclass.readout();
        let readout = BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
            // Same resolved class/message/trace/root identity. Only the context
            // now refers to the actual subclass allocation rather than erasing
            // its resultCode. Each callback delegates to that SAME superclass.
            describe: None, print_stack: Some(print), leaf_view: None,
            root_view: Some(root), get_cause: Some(cause),
            ..superclass.operations } };
        Exceptional::original(unsafe { Throwable::from_reference(ThrowableReference {
            data, retain, release, readout }) })
    }
    /// Original toAppSearchResult uses this class's actual constructor result
    /// code and same nullable detail message, not class-name inference.
    pub fn to_result<T>(&self) -> super::model::AppSearchResult<T> {
        let root = unsafe { self.0.superclass.readout().root() }.expect("original caused Exception root");
        let description = unsafe { root.description.as_ref() }.expect("original Exception description");
        super::model::AppSearchResult::failed(self.result_code(), description.message().map(<[u16]>::to_vec))
    }
}

// Original subclass virtual readout after Throwable erasure. The outer lease
// retains Fields; Fields owns exactly one reference to the original superclass.
// No root, trace, suppression state or cause is cloned by these borrowed ops.
// API: C:android.app.appsearch.exceptions.AppSearchException#<init>(int,String,Throwable)
unsafe extern "C" fn root(data: *const c_void) -> leaf::View {
    (*data.cast::<Fields>()).superclass.readout().root().expect("original Exception root")
}
// API: C:android.app.appsearch.exceptions.AppSearchException#<init>(int,String,Throwable)
unsafe extern "C" fn cause(data: *const c_void) -> Cause {
    let readout = (*data.cast::<Fields>()).superclass.readout();
    readout.operations.get_cause.expect("original Exception getCause")(readout.context)
}
// API: C:android.app.appsearch.exceptions.AppSearchException#<init>(int,String,Throwable)
unsafe extern "C" fn print(data: *const c_void, target: *const PrintStreamOrWriter) -> CallResult {
    let readout = (*data.cast::<Fields>()).superclass.readout();
    readout.operations.print_stack.expect("original Exception printStackTrace")(readout.context, target)
}

/// Original instanceof AppSearchException on a retained constructor-issued
/// readout. Not a class-name/function-address test or a registry of objects.
/// # Safety
/// The same original Throwable lease protects the readout through this call.
/// An AppSearch fact is issued only with this original subclass context.
pub(crate) unsafe fn projected_result<T>(readout: BorrowedException)
    -> Option<super::model::AppSearchResult<T>> {
    let root = readout.root()?;
    let description = root.description.as_ref()?;
    if description.catch_membership() != Some(CatchMembership::AppSearch) { return None; }
    let fields = &*readout.context.cast::<Fields>();
    Some(super::model::AppSearchResult::failed(fields.result_code,
        description.message().map(<[u16]>::to_vec)))
}

/// Same constructor fact/resultCode without allocating a message or result
/// before AppSearchResult's original logging decision.
pub(crate) unsafe fn projected_code(readout: BorrowedException) -> Option<i32> {
    let root = readout.root()?;
    let description = root.description.as_ref()?;
    if description.catch_membership() != Some(CatchMembership::AppSearch) { return None; }
    Some((*readout.context.cast::<Fields>()).result_code)
}

/// Projects only the original completion's producer readout; this stateless
/// carrier conversion does not depend on Framework's AndroidFuture class.
pub fn exceptional(error: &CallbackFailure) -> Result<Exceptional, CallbackFailure> {
    Exceptional::from_completion(error.clone().into_future_completion()).map_err(|_| error.clone())
}
