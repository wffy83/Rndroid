// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! This owner's original new RuntimeException(remote.toString()) catch boundary.
use binder::{LocalException, Status};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::{Description, native_throwable_text_release};
use std::ffi::c_void;
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    // Arbitrary UTF-16 message: do not advertise the UTF-8-only describe capability.
    describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
    runtime_exception: true, java_error: false, thread_death: false, unknown_host: false, dead_system: false,
};
pub(super) fn remote_message(status: Status) -> Status {
    let Some(original) = status.local_exception() else { return status; };
    let Some(readout) = (unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() })
        else { return status; };
    // Framework BinderProxy's immutable RemoteException producers expose the original
    // fields. Missing readout remains an explicit producer gap, never a formatted Status.
    let Some(view) = readout.root_view.or(readout.leaf_view) else { return status; };
    let view = unsafe { view(original.object()) };
    let Some(description) = (unsafe { view.description.as_ref() }) else { return status; };
    let text = description.text(); // Evaluate e.toString BEFORE constructing/capturing new error.
    if text.code != 0 {
        unsafe { native_throwable_text_release(text); }
        return status; // Shared formatting failure transport remains incomplete; don't invent text.
    }
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf16("java.lang.RuntimeException", Some(unsafe {
        std::slice::from_raw_parts(text.units, text.length)
    }));
    unsafe { native_throwable_text_release(text); }
    let exception = unsafe { LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (&LEAF as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    // Internal transport diagnostics remain, but the producer-declared unchecked leaf is
    // the thrown object. No cause is attached: Java called the String-only constructor.
    status.with_local_exception(exception)
}
