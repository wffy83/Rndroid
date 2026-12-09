// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context operation errors; native boundaries are not Android Throwables.
use native_handler_runtime::CallbackFailure;

/// Original Context operation plumbing. Native protocol diagnostics never acquire an
/// Android catch class merely because they share a Result with an original Throwable.
pub(super) enum OperationFailure {
    Original(CallbackFailure),
    Boundary(String),
}
impl From<CallbackFailure> for OperationFailure {
    fn from(value: CallbackFailure) -> Self { Self::Original(value) }
}
impl From<String> for OperationFailure {
    fn from(value: String) -> Self { Self::Boundary(value) }
}
impl From<&str> for OperationFailure {
    fn from(value: &str) -> Self { Self::Boundary(value.to_owned()) }
}
impl OperationFailure {
    pub(super) fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(value) => value, Self::Boundary(detail) => boundary(detail) }
    }
}

#[derive(Debug)]
struct NativeBoundary(String);
impl std::fmt::Display for NativeBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for NativeBoundary {}

/// Creates the existing Context-owned NativeBoundary, without Android catch membership.
#[cold]
#[inline(never)]
pub fn boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(NativeBoundary(message.into()))
}

#[cold]
#[inline(never)]
pub(super) fn file(error: impl Into<native_file_path_client::OperationError>) -> CallbackFailure {
    match error.into().into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        // Preserve the owned filesystem/path error when it has no original Throwable lease;
        // its diagnostic name is not evidence permitting a guessed Android exception.
        Err(error) => CallbackFailure::new(error),
    }
}

#[cold]
#[inline(never)]
pub(super) fn file_io(error: std::io::Error) -> CallbackFailure {
    // FilePath::from_native_path retains a failed original File operation inside
    // the I/O trait carrier. Unwrap only that declared Rust carrier type, not a
    // diagnostic string or a guessed Android exception class.
    if error.get_ref().map_or(false, |cause|
        cause.is::<native_file_path_client::OperationError>()) {
        let original = error.into_inner().expect("declared File operation carrier")
            .downcast::<native_file_path_client::OperationError>()
            .expect("checked original File operation type");
        file(*original)
    } else {
        CallbackFailure::new(error)
    }
}

pub(super) fn policy(failure: native_block_guard_abi::Failure) -> Result<(), CallbackFailure> {
    if failure.payload.is_null() { return Ok(()); }
    let mut original = native_thread_client::UncaughtFailure::success();
    original.error = native_thread_client::Failure { payload: failure.payload,
        destroy: failure.destroy, describe: failure.describe };
    if !failure.readout.is_null() {
        original.readout = unsafe { *failure.readout.cast::<native_throwable_print_abi::BorrowedException>() };
        original.thread_death = original.readout.operations.thread_death;
    }
    // Handler uses the original readout.context when the ownership wrapper has no printer.
    Err(unsafe { CallbackFailure::from_uncaught(original) })
}

pub(super) fn argument(message: &str) -> CallbackFailure {
    leaf_exception("java.lang.IllegalArgumentException", Some(message), true)
}

pub(super) fn null_pointer() -> CallbackFailure {
    leaf_exception("java.lang.NullPointerException", None, true)
}

pub(super) fn illegal_state(message: &str) -> CallbackFailure {
    leaf_exception("java.lang.IllegalStateException", Some(message), true)
}

/// ApplicationPackageManager and ContextImpl's original checked missing-package throw.
/// The package is the constructor message, not a guessed description of a Binder failure.
pub fn package_name_not_found(package: &str) -> CallbackFailure {
    leaf_exception_with_membership("android.content.pm.PackageManager$NameNotFoundException",
        Some(package), false, Some(native_throwable_text_abi::CatchMembership::NameNotFound))
}

fn leaf_exception(class: &'static str, message: Option<&str>, runtime_exception: bool) -> CallbackFailure {
    leaf_exception_with_membership(class, message, runtime_exception, None)
}

fn leaf_exception_with_membership(class: &'static str, message: Option<&str>,
    runtime_exception: bool, membership: Option<native_throwable_text_abi::CatchMembership>)
    -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let operations = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false,
        runtime_exception,
    };
    let mut description = native_throwable_text_abi::Description::utf8(class, message);
    if let Some(membership) = membership { description = description.with_catch_membership(membership); }
    unsafe {
        let payload = leaf::native_throwable_leaf_create(
            description,
            native_stack_trace_capture());
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(leaf::native_throwable_leaf_release), describe: operations.describe },
            thread_death: false, print_stack: operations.print_stack,
            readout: BorrowedException { context: payload, operations },
        })
    }
}
