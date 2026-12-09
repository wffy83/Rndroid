// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original disk-policy Violation and RuntimeException(message, cause) construction.
//! Captures belong to their two producer sites, never BlockGuard/File/Handler forwarding.
use super::{NativeStrictModeError, NativeStrictModeStackTrace, NativeStrictModeViolationKind};
use native_throwable_print_abi::{caused, leaf, BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, fmt, sync::Arc};

struct Reference {
    object: *mut c_void,
    readout: LocalExceptionReadout,
    retain: unsafe extern "C" fn(*mut c_void),
    release: unsafe extern "C" fn(*mut c_void),
}
// Original shared Throwable objects and their fields are immutable. Both original owners
// provide concurrent readout and release on the final holder's thread.
unsafe impl Send for Reference {}
unsafe impl Sync for Reference {}
impl Drop for Reference {
    fn drop(&mut self) { unsafe { (self.release)(self.object); } }
}

/// A retained reference to the actual producer's shared Throwable, not another capture.
#[derive(Clone)]
pub struct OriginalThrowable(Arc<Reference>);
impl PartialEq for OriginalThrowable {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for OriginalThrowable {}
impl std::hash::Hash for OriginalThrowable {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Violation's cause contribution is its toString, not pointer identity.
        std::hash::Hash::hash(&self.to_string(), state);
    }
}
impl fmt::Debug for OriginalThrowable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl fmt::Display for OriginalThrowable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        unsafe extern "C" fn append(output: *mut c_void, bytes: *const u8, length: usize) {
            (*output.cast::<String>()).push_str(&String::from_utf8_lossy(
                std::slice::from_raw_parts(bytes, length)));
        }
        let Some(describe) = self.0.readout.describe else {
            return f.write_str("original StrictMode Throwable description unavailable");
        };
        let mut text = String::new();
        unsafe { describe(self.0.object, (&mut text as *mut String).cast(), append); }
        f.write_str(&text)
    }
}
impl OriginalThrowable {
    /// Retains the already-constructed original cause and reads its existing
    /// stack. This is not another Throwable constructor or capture at a reporter.
    pub(super) fn from_local_cause(original: binder::LocalException)
        -> Result<(NativeStrictModeStackTrace, Self), native_handler_runtime::CallbackFailure> {
        let operations = unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() }
            .copied().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "StrictMode cause lacks its original Throwable readout")))?;
        let borrowed = BorrowedException { context: original.object(), operations };
        let root = unsafe { borrowed.root() }.ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "StrictMode cause lacks its original Throwable fields")))?;
        let stack = if root.stack_trace_empty {
            NativeStrictModeStackTrace::from_frames(Vec::new())
        } else {
            if root.trace.is_null() {
                return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "StrictMode cause stack capture is unavailable")));
            }
            super::copy_native_stack(root.trace).map_err(NativeStrictModeError::into_callback_failure)?
        };
        let (object, _, retain, release) = original.into_raw_parts();
        Ok((stack, Self(Arc::new(Reference { object, readout: operations, retain, release }))))
    }

    pub(super) fn readout(&self) -> BorrowedException {
        BorrowedException { context: self.0.object, operations: self.0.readout }
    }
    fn cause(&self) -> Cause {
        unsafe { (self.0.retain)(self.0.object); }
        Cause { context: self.0.object, release: Some(self.0.release),
            describe: self.0.readout.describe, print_stack: self.0.readout.print_stack,
            readout: self.readout() }
    }
}

/// The same original capture supplies ViolationInfo's projection and its retained Violation.
pub(super) fn disk_violation(kind: &NativeStrictModeViolationKind)
    -> Result<(NativeStrictModeStackTrace, Option<OriginalThrowable>), NativeStrictModeError> {
    let class = match kind {
        NativeStrictModeViolationKind::DiskRead => "android.os.strictmode.DiskReadViolation",
        NativeStrictModeViolationKind::DiskWrite => "android.os.strictmode.DiskWriteViolation",
        NativeStrictModeViolationKind::UnbufferedIo => "android.os.strictmode.UnbufferedIoViolation",
        // Other rules keep their existing explicit readout gap; this is the reached file path.
        _ => return super::capture_native_stack().map(|stack| (stack, None)),
    };
    let mut trace = std::ptr::null_mut();
    let status = unsafe { super::native_stack_capture(&mut trace) };
    if status != super::STATUS_OK { return Err(NativeStrictModeError::DiagnosticCapture(status)); }
    let capture = super::CapturedStack(trace);
    let stack = super::copy_native_stack(capture.0)?;
    // Original Violation(null) captures before storing its null detailMessage.
    let description = Description::utf8(class, None);
    let complete = description.code() == 0;
    let object = unsafe { leaf::native_throwable_leaf_create(description, capture.0) };
    std::mem::forget(capture); // The original shared leaf now owns this exact capture.
    let readout = LocalExceptionReadout { print_no_args: None,
        describe: complete.then_some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: false,
    };
    Ok((stack, Some(OriginalThrowable(Arc::new(Reference { object, readout,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release })))))
}

pub(super) fn thread_policy_death(cause: &OriginalThrowable) -> OriginalThrowable {
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    // Original onThreadPolicyViolation throws AFTER its preceding logging/delegated penalties.
    // This is a new root capture, not a replacement for the original Violation cause capture.
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.RuntimeException",
        Some("StrictMode ThreadPolicy violation"));
    let complete = description.code() == 0;
    let object = unsafe { caused::native_throwable_caused_create(description, trace, cause.cause()) };
    let readout = LocalExceptionReadout { print_no_args: None,
        describe: complete.then_some(caused::native_throwable_caused_describe_utf8),
        print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
        root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause),
        unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: true,
    };
    OriginalThrowable(Arc::new(Reference { object, readout,
        retain: caused::native_throwable_caused_retain, release: caused::native_throwable_caused_release }))
}

/// The IllegalAccessException constructed by assertUiContext. Its original capture is shared
/// by the violation cause and Log.e, never recaptured by a forwarding callback.
pub(super) fn ui_context_cause(message: &[u16])
    -> Result<(NativeStrictModeStackTrace, OriginalThrowable), NativeStrictModeError> {
    let mut trace = std::ptr::null_mut();
    let status = unsafe { super::native_stack_capture(&mut trace) };
    if status != super::STATUS_OK { return Err(NativeStrictModeError::DiagnosticCapture(status)); }
    let capture = super::CapturedStack(trace);
    let stack = super::copy_native_stack(capture.0)?;
    let description = Description::utf16("java.lang.IllegalAccessException", Some(message));
    let complete = description.code() == 0;
    let object = unsafe { leaf::native_throwable_leaf_create(description, capture.0) };
    std::mem::forget(capture);
    let readout = LocalExceptionReadout { print_no_args: None,
        describe: complete.then_some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false,
        runtime_exception: false,
    };
    Ok((stack, OriginalThrowable(Arc::new(Reference { object, readout,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release }))))
}

pub(super) fn status_readout(status: &binder::Status) -> BorrowedException {
    let Some(original) = status.local_exception() else { return BorrowedException::UNAVAILABLE; };
    let Some(operations) = (unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() })
        else { return BorrowedException::UNAVAILABLE; };
    BorrowedException { context: original.object(), operations: *operations }
}

pub(super) fn thread_readout(error: &NativeStrictModeError) -> BorrowedException {
    match error {
        NativeStrictModeError::ViolationDeath(_, Some(original)) => original.readout(),
        NativeStrictModeError::ActivityManagerReport(status) => status_readout(status),
        NativeStrictModeError::ReportFailure(error) => native_throwable_sdk::borrowed_readout(error)
            .unwrap_or(BorrowedException::UNAVAILABLE),
        _ => BorrowedException::UNAVAILABLE,
    }
}

unsafe extern "C" fn destroy(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<NativeStrictModeError>()));
}
unsafe extern "C" fn describe(error: *const c_void, output: *mut c_void,
    emit: native_throwable_text_abi::Text) {
    let error = &*error.cast::<NativeStrictModeError>();
    let readout = thread_readout(error);
    if let Some(describe) = readout.operations.describe {
        describe(readout.context, output, emit);
    } else {
        let text = error.to_string();
        emit(output, text.as_ptr(), text.len());
    }
}
unsafe extern "C" fn print(error: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let readout = thread_readout(&*error.cast::<NativeStrictModeError>());
    readout.operations.print_stack.expect("retained original StrictMode printer")(readout.context, target)
}
impl NativeStrictModeError {
    /// Original producer failure, including its exception root/cause, to the shared Handler.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        if let Self::ReportFailure(original) = self { return original; }
        let readout = thread_readout(&self);
        if readout.context.is_null() { return native_handler_runtime::CallbackFailure::new(self); }
        let error = native_thread_abi::UncaughtFailure {
            thread_death: readout.operations.thread_death,
            print_stack: readout.operations.print_stack.map(|_| print as native_thread_abi::PrintStack),
            readout,
            error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(destroy), describe: Some(describe) },
        };
        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(error) }
    }
}
