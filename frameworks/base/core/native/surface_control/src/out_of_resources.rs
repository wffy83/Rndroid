// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Surface.OutOfResourcesException's original RuntimeException(String) construction.
//! Only the concrete class fact belongs here; Throwable fields/capture remain core-oj.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_sdk::{ConstructorResult, ThrowableReference};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::c_void;

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

pub(super) fn warn_missing_surface_name() -> Result<(), CallbackFailure> {
    struct ThrowableLease(*mut c_void);
    impl Drop for ThrowableLease {
        fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.0); } }
    }
    // Builder.build's new Throwable(): class/message/stack are produced by the
    // existing core-oj leaf allocator. Log borrows this whole root until its
    // synchronous printer returns; a printing failure escapes before flags change.
    let throwable = ThrowableLease(unsafe { leaf::native_throwable_leaf_create(
        Description::utf16("java.lang.Throwable", None), native_stack_trace_capture()) });
    let readout = BorrowedException { context: throwable.0, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false,
    } };
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
        &"SurfaceControl".to_utf16_vec(),
        &"Missing name for SurfaceControl".to_utf16_vec(), readout) }
        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

pub(super) fn new_message(message: Option<&[u16]>) -> CallbackFailure {
    // Surface.java1048–1053: no extra state or special stack/cause behavior.
    // This is the same leaf allocator used by RuntimeException(String), not a
    // Native diagnostic reclassified from Display or status-code text.
    unsafe {
        let trace = native_stack_trace_capture();
        let description = Description::utf16("android.view.Surface$OutOfResourcesException", message)
            .with_catch_membership(CatchMembership::SurfaceOutOfResources);
        let data = leaf::native_throwable_leaf_create(description, trace);
        native_throwable_sdk::constructor_failure(ConstructorResult {
            reference: ThrowableReference {
                data,
                retain: leaf::native_throwable_leaf_retain,
                release: leaf::native_throwable_leaf_release,
                readout: BorrowedException {
                    context: data,
                    operations: LocalExceptionReadout { print_no_args: None,
                        describe: None,
                        print_stack: Some(leaf::native_throwable_leaf_print),
                        leaf_view: Some(leaf::native_throwable_leaf_view),
                        root_view: None,
                        get_cause: None,
                        unknown_host: false,
                        dead_system: false,
                        thread_death: false,
                        runtime_exception: true,
                        java_error: false,
                    },
                },
            },
            failure: std::ptr::null_mut(),
        })
    }
}
