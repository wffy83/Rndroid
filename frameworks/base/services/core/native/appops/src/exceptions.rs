// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppOps leaf failures. Throwable storage, printing and capture remain shared.
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;

static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false,
    runtime_exception: true, root_view: None, get_cause: None,
    unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..LEAF };

pub(crate) fn null_pointer() -> binder::Status {
    null_pointer_message(None)
}

/// The dereference in AppOpsService's history Consumer, invoked on its Executor worker.
pub fn historical_consumer_null_pointer() -> binder::Status {
    // ART common_throws.cc ThrowNullPointerExceptionForMethodAccessImpl; this is the
    // original failed invocation, not a class inferred from an upstream error message.
    null_pointer_message(Some("Attempt to invoke virtual method 'int android.app.AppOpsManager$HistoricalOps.getUidCount()' on a null object reference"))
}

fn null_pointer_message(message: Option<&str>) -> binder::Status {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.NullPointerException", message);
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE };
    let exception = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, message)
        .with_local_exception(exception)
}
