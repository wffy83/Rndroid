// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original JSONException's checked category and shared Throwable fields/capture.
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{leaf, caused, BorrowedException, LocalExceptionReadout, Cause};
use native_throwable_sdk::{ConstructorResult, ThrowableReference};
use native_throwable_text_abi::Description;
use std::ffi::c_void;
pub(in crate::native_json) type Result<T> = std::result::Result<T, Error>;
pub(in crate::native_json) struct Error { pub(in crate::native_json) original: CallbackFailure, pub(in crate::native_json) is_json: bool }
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
fn throwable(class: &'static str, message: &[u16], cause: Option<Cause>, runtime: bool) -> CallbackFailure {
    unsafe {
        let trace = native_stack_trace_capture();
        let (data, retain, release, operations) = if let Some(cause) = cause {
            let data = caused::native_throwable_caused_create(Description::utf16(class, Some(message)), trace, cause);
            (data, caused::native_throwable_caused_retain as unsafe extern "C" fn(*mut c_void),
                caused::native_throwable_caused_release as unsafe extern "C" fn(*mut c_void),
                LocalExceptionReadout { print_no_args: None, print_stack: Some(caused::native_throwable_caused_print),
                    root_view: Some(caused::native_throwable_caused_root_view),
                    get_cause: Some(caused::native_throwable_caused_get_cause), leaf_view: None,
                    describe: None, unknown_host: false, dead_system: false, thread_death: false,
                    runtime_exception: runtime, java_error: false })
        } else {
            let data = leaf::native_throwable_leaf_create(Description::utf16(class, Some(message)), trace);
            (data, leaf::native_throwable_leaf_retain as unsafe extern "C" fn(*mut c_void),
                leaf::native_throwable_leaf_release as unsafe extern "C" fn(*mut c_void),
                LocalExceptionReadout { print_no_args: None, print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
                    get_cause: None, describe: None, unknown_host: false, dead_system: false,
                    thread_death: false, runtime_exception: runtime, java_error: false })
        };
        native_throwable_sdk::constructor_failure(ConstructorResult { reference: ThrowableReference {
            data, retain, release, readout: BorrowedException { context: data, operations } },
            failure: std::ptr::null_mut() })
    }
}
impl Error {
    pub(in crate::native_json) fn json(message: Vec<u16>) -> Self {
        Self { original: throwable("org.json.JSONException", &message, None, false), is_json: true }
    }
    pub(in crate::native_json) fn index(index: i32, size: usize) -> Self {
        let original = throwable("java.lang.IndexOutOfBoundsException",
            &super::units(&format!("Index: {index}, Size: {size}")), None, true);
        let cause = native_throwable_sdk::retained_cause(&original)
            .expect("original freshly created bounds exception");
        Self { original: throwable("org.json.JSONException",
            &super::units(&format!("Index {index} out of range [0..{size})")), Some(cause), false), is_json: true }
    }
    pub(in crate::native_json) fn null() -> Self {
        Self { original: native_throwable_sdk::null_pointer_failure(), is_json: false }
    }
    pub(in crate::native_json) fn transfer(self) -> crate::native_json_sdk_abi::Failure {
        crate::native_json_sdk_abi::Failure { original: self.original.into_owned_handle(), is_json: self.is_json }
    }
}
