// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original vibrator-owner leaf failures, with shared Throwable storage and producer capture.
use binder::{ExceptionCode, Status};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8), print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..LEAF };
#[allow(dead_code)] // Settings constructor only; controller uses the same stateless leaf adapter.
pub(crate) fn null_pointer(message: &str) -> Status {
    exception("java.lang.NullPointerException", ExceptionCode::NULL_POINTER, message)
}
pub(crate) fn exception(class: &'static str, code: ExceptionCode, message: &str) -> Status {
    exception_optional_message(class, code, Some(message))
}
pub(crate) fn exception_optional_message(class: &'static str, code: ExceptionCode, message: Option<&str>) -> Status {
    attach_exception(Status::new_exception_str(code, message), class, message)
}
#[allow(dead_code)] // Used only by the same-owner Records removeFirst path, not Settings.
pub(crate) fn no_such_element() -> Status {
    // This unchecked class has no Parcel exception encoding. Preserve its real Throwable;
    // never label it IllegalStateException or manufacture a checked RemoteException.
    attach_exception(Status::from_raw_transaction_error(binder::StatusCode::UNKNOWN_ERROR as i32, 0),
        "java.util.NoSuchElementException", None)
}
fn attach_exception(status: Status, class: &'static str, message: Option<&str>) -> Status {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8(class, message);
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    status.with_local_exception(original)
}
