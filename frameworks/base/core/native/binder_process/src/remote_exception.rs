// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/RemoteException.java
// Copyright (C) 2006 The Android Open Source Project

//! RemoteException.rethrowFromSystemServer for the original immutable Throwable references
//! supplied by Framework BinderProxy. This does not synthesize an exception from erased NDK
//! fields; producers lacking a Throwable/readout still retain their explicitly incomplete
//! status. Full caused-Throwable Log filtering remains a separate shared-runtime gap.
use binder::{LocalException, Status};
use native_handler_failure_client::CallbackFailure;
use native_throwable_print_abi::{leaf, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::ffi::c_void;
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
static DEAD_SYSTEM: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: false,
    root_view: None, get_cause: None, unknown_host: false, dead_system: true,
};
static REMOTE_EXCEPTION: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, dead_system: false, ..DEAD_SYSTEM
};

/// Original explicit `new RemoteException(message)`, not a mapped Binder transport status.
/// The shared Throwable owner captures and retains the checked exception at its throw site.
pub fn new_exception(message: &str) -> CallbackFailure {
    new_exception_nullable(Some(message))
}

/// Original `new RemoteException()`; a null detail message is not an empty String.
pub fn new_exception_without_message() -> CallbackFailure {
    new_exception_nullable(None)
}

fn new_exception_nullable(message: Option<&str>) -> CallbackFailure {
    new_exception_description(|| Description::utf8("android.os.RemoteException", message))
}

/// Original RemoteException(String) retaining the actual UTF-16 detail String,
/// including StringWriter output; this is not a Binder status diagnostic.
pub fn new_exception_utf16(message: Option<&[u16]>) -> CallbackFailure {
    new_exception_description(|| Description::utf16("android.os.RemoteException", message))
}

fn new_exception_description(description: impl FnOnce() -> Description) -> CallbackFailure {
    let trace = unsafe { native_stack_trace_capture() };
    let description = description().with_catch_membership(native_throwable_text_abi::CatchMembership::Exception)
        .with_parcel_exception_code(0);
    let payload = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { CallbackFailure::from_uncaught(
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload,
                destroy: Some(leaf::native_throwable_leaf_release),
                describe: REMOTE_EXCEPTION.describe,
            },
            thread_death: false,
            print_stack: REMOTE_EXCEPTION.print_stack,
            readout: native_thread_abi::BorrowedException {
                context: payload, operations: REMOTE_EXCEPTION,
            },
        }) }
}

/// Construct at the original catch/rethrow site, retaining the actual cause identity/capture.
/// DeadObject instead constructs a NEW DeadSystemException; the old transport exception is
/// not its cause. Only producer-supplied readouts are interpreted, never guessed from codes.
pub fn rethrow_from_system_server(status: Status) -> Status {
    // Keep the genuine existing transport fallback; a local Throwable takes precedence.
    let dead = matches!(crate::original_remote_exception(&status),
        Some(crate::OriginalRemoteException::DeadObject))
        || (status.local_exception().is_none() && status.is_dead_object());
    let cause = if dead { new_dead_system_exception() } else {
        let Some(cause) = status.local_exception().cloned() else { return status; };
        cause
    };
    let Some(original) = runtime_exception_from_cause(cause, dead) else { return status; };
    // Only a genuine incoming failure Status carries the existing wire diagnostic.
    status.with_local_exception(original)
}

fn new_dead_system_exception() -> LocalException {
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("android.os.DeadSystemException", None)
        .with_catch_membership(native_throwable_text_abi::CatchMembership::Exception).with_parcel_exception_code(0);
    unsafe { LocalException::from_owned(leaf::native_throwable_leaf_create(description, trace),
        (&DEAD_SYSTEM as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) }
}

// The same original constructor is shared by Status and local-interface catch/rethrow.
// DeadObject's cause is a NEW DeadSystemException, never the old transport exception.
fn runtime_exception_from_cause(cause: LocalException, dead: bool) -> Option<LocalException> {
    let operations=unsafe{*cause.readout().cast::<LocalExceptionReadout>().as_ref()?};
    let (object,_,_,release)=cause.into_raw_parts();
    let cause=Cause{context:object,release:Some(release),describe:operations.describe,
        print_stack:operations.print_stack,
        readout:native_throwable_print_abi::BorrowedException{context:object,operations}};
    let class=if dead{"android.os.DeadSystemRuntimeException"}else{"java.lang.RuntimeException"};
    let failure=match unsafe{native_throwable_sdk::runtime_exception_declared_cause_owned(class,cause)}{
        Ok(value)=>value.into_callback_failure(),Err(original)=>original,
    };
    Some(crate::failure::callback_failure_local_exception(failure))
}

/// The same Java catch/rethrow for a synchronous local interface's original failure.
/// Unknown/non-Remote failures return this exact Runtime lease, without a new class, stack,
/// message or catch. Missing Throwable/type readout therefore remains an explicit P1 rather
/// than being guessed from a CallbackFailure description or a fabricated transport code.
pub fn rethrow_callback_failure_from_system_server(
    failure: CallbackFailure,
) -> CallbackFailure {
    let original = crate::failure::callback_failure_local_exception(failure.clone());
    let dead = match crate::original_remote_exception_local(&original) {
        Some(crate::OriginalRemoteException::Remote) => false,
        Some(crate::OriginalRemoteException::DeadObject) => true,
        // RuntimeException, Error and unavailable/custom type readouts escape unchanged.
        None => return failure,
    };
    let cause = if dead { new_dead_system_exception() } else { original };
    let Some(thrown) = runtime_exception_from_cause(cause, dead) else { return failure; };
    let operations = unsafe { *thrown.readout().cast::<LocalExceptionReadout>() };
    let (payload, _, _, release) = thrown.into_raw_parts();
    unsafe { CallbackFailure::from_uncaught(
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload, destroy: Some(release), describe: operations.describe,
            },
            thread_death: operations.thread_death,
            print_stack: operations.print_stack,
            readout: native_thread_abi::BorrowedException { context: payload, operations },
        }) }
}

/// Original RemoteException.rethrowAsRuntimeException catch site. In contrast
/// to rethrowFromSystemServer, DeadObject remains the SAME original cause;
/// there is no new DeadSystemException or DeadSystemRuntimeException here.
/// Non-Remote Runtime/Error failures are not caught or recaptured.
pub fn rethrow_callback_failure_as_runtime_exception(
    failure: CallbackFailure,
) -> CallbackFailure {
    let original = crate::failure::callback_failure_local_exception(failure.clone());
    match crate::original_remote_exception_local(&original) {
        Some(crate::OriginalRemoteException::Remote) | Some(crate::OriginalRemoteException::DeadObject) => {},
        None => return failure,
    }
    let Some(thrown) = runtime_exception_from_cause(original, false) else { return failure; };
    let operations = unsafe { *thrown.readout().cast::<LocalExceptionReadout>() };
    let (payload, _, _, release) = thrown.into_raw_parts();
    unsafe { CallbackFailure::from_uncaught(
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload, destroy: Some(release), describe: operations.describe },
            thread_death: operations.thread_death, print_stack: operations.print_stack,
            readout: native_thread_abi::BorrowedException { context: payload, operations },
        }) }
}

/// RemoteException.rethrowFromSystemServer on its original retained receiver.
/// The original owner selects DeadObject versus Remote and preserves the actual cause;
/// no transport diagnostic or display text crosses the SDK as a replacement exception.
///
/// # Safety
/// `failure` transfers one unconsumed Runtime CF handle. The returned CF is owned and
/// uses resident original Throwable operations until its final release.
// API: M:android.os.RemoteException#rethrowFromSystemServer()
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_remote_exception_sdk_rethrow_from_system_server(
    failure: *mut c_void,
) -> *mut c_void {
    rethrow_callback_failure_from_system_server(
        CallbackFailure::from_owned_handle(failure))
        .into_owned_handle()
}
