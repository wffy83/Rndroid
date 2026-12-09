// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android_util_Binder.signalExceptionForError at BinderProxy.transact's original ingress.
//! Transact allows checked RemoteException; Parcel writes use the original unchecked boundary.
//! UNKNOWN_TRANSACTION is handled by transact itself (false). NDK/HAL errors are unchanged.
use binder::{ExceptionCode, LocalException, Status, StatusCode};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
#[cfg(target_os = "android")]
use native_throwable_print_abi::{caused, Cause};
use native_throwable_text_abi::{CatchMembership, Description};
use std::{borrow::Cow, ffi::c_void};
#[cfg(target_os="android")]
use native_utf16::EncodeUtf16 as _;
#[cfg(not(target_os="android"))]
use std::sync::Arc;

// ServiceSpecificException retains the original Throwable fields and its additional code.
// Only toString is overridden; getMessage/root identity/suppression remain on the same leaf.
#[cfg(not(target_os="android"))]
struct ServiceSpecific {
    leaf: *mut c_void,
    code: i32,
}
#[cfg(not(target_os="android"))]
unsafe impl Send for ServiceSpecific {}
#[cfg(not(target_os="android"))]
unsafe impl Sync for ServiceSpecific {}
#[cfg(not(target_os="android"))]
impl Drop for ServiceSpecific {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.leaf); } }
}
#[cfg(not(target_os="android"))]
unsafe extern "C" fn specific_retain(raw: *mut c_void) {
    Arc::increment_strong_count(raw.cast::<ServiceSpecific>());
}
#[cfg(not(target_os="android"))]
unsafe extern "C" fn specific_release(raw: *mut c_void) {
    drop(Arc::from_raw(raw.cast::<ServiceSpecific>()));
}
#[cfg(not(target_os="android"))]
unsafe extern "C" fn specific_view(raw: *const c_void) -> leaf::View {
    let mut view=leaf::native_throwable_leaf_view((*raw.cast::<ServiceSpecific>()).leaf);
    view.format_receiver=raw;view.to_string=Some(host_specific_format);view
}
// API: M:java.lang.Object#toString()
#[cfg(not(target_os="android"))]
unsafe extern "C" fn host_specific_format(raw:*const c_void)->native_throwable_print_abi::Formatted{
    native_throwable_print_abi::formatted_text(native_throwable_text_abi::native_throwable_message_described(raw,specific_describe))
}
#[cfg(not(target_os="android"))]
unsafe extern "C" fn specific_describe(raw: *const c_void, context: *mut c_void,
    emit: native_throwable_text_abi::Text) {
    let value = &*raw.cast::<ServiceSpecific>();
    leaf::native_throwable_leaf_describe_utf8(value.leaf, context, emit);
    let suffix = format!(" (code {})", value.code);
    emit(context, suffix.as_ptr(), suffix.len());
}
#[cfg(not(target_os="android"))]
unsafe extern "C" fn specific_print(raw: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::native_throwable_print_exception(
        native_throwable_print_abi::BorrowedException { context: raw, operations: SPECIFIC }, target)
}
#[cfg(not(target_os="android"))]
static SPECIFIC: LocalExceptionReadout = LocalExceptionReadout {
    describe: Some(specific_describe), print_stack: Some(specific_print),
    leaf_view: Some(specific_view), ..RUNTIME
};

/// Producer-declared built-in toString override. Only this exact resident producer table
/// owns ServiceSpecific's code; an arbitrary diagnostic describe is never a virtual method.
pub(super) fn builtin_service_specific_code(original: &LocalException) -> Option<i32> {
    #[cfg(target_os="android")]
    {
        let operations=unsafe{*original.readout().cast::<LocalExceptionReadout>().as_ref()?};
        return unsafe{native_service_specific_exception_sdk::code_from_readout(
            native_throwable_print_abi::BorrowedException{context:original.object(),operations})};
    }
    #[cfg(not(target_os="android"))]
    {
    if original.readout() != (&SPECIFIC as *const LocalExceptionReadout).cast() { return None; }
    Some(unsafe { (*original.object().cast::<ServiceSpecific>()).code })
    }
}

pub(super) fn project_native_aidl_status(status: Status) -> Status {
    use ExceptionCode as E;
    if status.is_ok() || status.local_exception().is_some() { return status; }
    #[cfg(target_os="android")]
    if status.exception_code()==E::SERVICE_SPECIFIC{
        // C++ Status always supplies nonnull String16, even for an empty message.
        // The APP client invokes the original public constructor in Framework;
        // it does not link another copy of this exception class/fields.
        let message=status.exception_message().to_utf16_vec();
        let failure=native_service_specific_exception_sdk::exception(status.service_specific_error(),Some(&message));
        return crate::failure::callback_failure_with_status(failure,status);
    }
    let class = match status.exception_code() {
        E::SECURITY => "java.lang.SecurityException",
        E::BAD_PARCELABLE => "android.os.BadParcelableException",
        E::ILLEGAL_ARGUMENT => "java.lang.IllegalArgumentException",
        E::NULL_POINTER => "java.lang.NullPointerException",
        E::ILLEGAL_STATE => "java.lang.IllegalStateException",
        E::NETWORK_MAIN_THREAD => "android.os.NetworkOnMainThreadException",
        E::UNSUPPORTED_OPERATION => "java.lang.UnsupportedOperationException",
        E::SERVICE_SPECIFIC => "android.os.ServiceSpecificException",
        _ => return status,
    };
    // C++ Status always serializes a non-null String16, including an empty message.
    // NetworkOnMainThreadException is the one no-argument constructor in this switch.
    let message = status.exception_message();
    let message = if status.exception_code() == E::NETWORK_MAIN_THREAD { None }
        else { Some(message.as_str()) };
    let trace = unsafe { native_stack_trace_capture() };
    let membership = match status.exception_code() {
        E::SECURITY => CatchMembership::Security,
        E::ILLEGAL_ARGUMENT => CatchMembership::IllegalArgument,
        E::NULL_POINTER => CatchMembership::NullPointer,
        _ => CatchMembership::Other,
    };
    let description = Description::utf8(class, message).with_catch_membership(membership)
        .with_parcel_exception_code(status.exception_code() as i8);
    let complete = description.code() == 0;
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    #[cfg(not(target_os="android"))]
    if status.exception_code() == E::SERVICE_SPECIFIC && complete {
        let value = Arc::new(ServiceSpecific { leaf: root, code: status.service_specific_error() });
        let original=unsafe { LocalException::from_owned(Arc::into_raw(value).cast_mut().cast(),
            (&SPECIFIC as *const LocalExceptionReadout).cast(), specific_retain, specific_release) };
        return status.with_local_exception(original);
    }
    let readout = if complete { &RUNTIME } else { &RUNTIME_INCOMPLETE };
    let original=unsafe { LocalException::from_owned(root, (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    status.with_local_exception(original)
}

extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_framework_binder_proxy_log_error(code: i32, size: i32);
}

static RUNTIME: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static OTHER: LocalExceptionReadout = LocalExceptionReadout {
    runtime_exception: false, ..RUNTIME
};
static ERROR: LocalExceptionReadout = LocalExceptionReadout {
    java_error: true, ..OTHER
};
static RUNTIME_INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..RUNTIME
};
static OTHER_INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..OTHER
};
static ERROR_INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..ERROR
};

#[cfg(target_os = "android")]
pub(super) unsafe fn bad_parcelable_message(message: *const u16, length: usize)
    -> native_throwable_sdk::ConstructorResult {
    bad_parcelable_class_message("android.os.BadParcelableException", message, length)
}

// Original package-private BadTypeParcelableException(String) delegates to the same
// BadParcelableException superclass. This is a same-Framework Rust constructor, not
// another public API/C export, and keeps shared CoreOj Throwable/trace ownership.
#[cfg(target_os = "android")]
pub(super) unsafe fn bad_type_parcelable_message(message: *const u16, length: usize)
    -> native_throwable_sdk::ConstructorResult {
    bad_parcelable_class_message("android.os.BadTypeParcelableException", message, length)
}

#[cfg(target_os = "android")]
unsafe fn bad_parcelable_class_message(class: &'static str, message: *const u16, length: usize)
    -> native_throwable_sdk::ConstructorResult {
    let message = if message.is_null() { None } else {
        Some(std::slice::from_raw_parts(message, length))
    };
    let trace = native_stack_trace_capture();
    let description = Description::utf16(class, message)
        .with_catch_membership(CatchMembership::Other)
        .with_parcel_exception_code(-2); // This actual BadParcelableException(String) producer.
    // The original input is UTF-16, including isolated surrogates. Never install
    // the UTF-8-only diagnostic callback on this constructor's shared fields.
    let operations = RUNTIME_INCOMPLETE;
    let data = leaf::native_throwable_leaf_create(description, trace);
    native_throwable_sdk::ConstructorResult {
        reference: native_throwable_sdk::ThrowableReference {
            data, retain: leaf::native_throwable_leaf_retain,
            release: leaf::native_throwable_leaf_release,
            readout: native_throwable_print_abi::BorrowedException { context: data, operations },
        },
        failure: std::ptr::null_mut(),
    }
}

/// Same Framework BadParcelableException(String,Throwable) constructor used
/// by BaseParceledListSlice's RemoteException catch. The original cause is adopted.
#[cfg(target_os = "android")]
pub(super) unsafe fn bad_parcelable_message_cause(message: Option<&[u16]>, cause: Cause)
    -> native_throwable_sdk::ConstructorResult {
    let trace = native_stack_trace_capture();
    let description = Description::utf16("android.os.BadParcelableException", message)
        .with_catch_membership(CatchMembership::Other).with_parcel_exception_code(-2);
    let operations = LocalExceptionReadout {
        describe: None,
        print_stack: Some(caused::native_throwable_caused_print),
        leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause), ..RUNTIME
    };
    let data = caused::native_throwable_caused_create(description, trace, cause);
    native_throwable_sdk::ConstructorResult {
        reference: native_throwable_sdk::ThrowableReference {
            data, retain: caused::native_throwable_caused_retain,
            release: caused::native_throwable_caused_release,
            readout: native_throwable_print_abi::BorrowedException { context: data, operations },
        }, failure: std::ptr::null_mut(),
    }
}

pub(crate) fn signal_transaction_error(code: i32, size: i32) -> Status {
    signal_error(code, size, true)
}

pub(crate) fn signal_parcel_error(code: i32) -> Status {
    signal_error(code, 0, false)
}

fn signal_error(code: i32, size: i32, can_throw_remote: bool) -> Status {
    use ExceptionCode as E;
    use StatusCode as S;
    // Select the original exception class, nullable message and Parcel encoding. A Runtime
    // class not in Parcel.writeException's list remains unencodable, not IllegalStateException.
    let (class, message, runtime, encoding): (&str, Option<Cow<'_, str>>, bool, Option<E>) = match code {
        n if n == S::UNKNOWN_ERROR as i32 => ("java.lang.RuntimeException", Some("Unknown error".into()), true, None),
        n if n == S::NO_MEMORY as i32 => ("java.lang.OutOfMemoryError", None, false, None),
        n if n == S::INVALID_OPERATION as i32 => ("java.lang.UnsupportedOperationException", None, true, Some(E::UNSUPPORTED_OPERATION)),
        n if n == S::BAD_VALUE as i32 || n == S::BAD_TYPE as i32 => ("java.lang.IllegalArgumentException", None, true, Some(E::ILLEGAL_ARGUMENT)),
        n if n == S::BAD_INDEX as i32 => ("java.lang.IndexOutOfBoundsException", None, true, None),
        n if n == S::NAME_NOT_FOUND as i32 => ("java.util.NoSuchElementException", None, true, None),
        n if n == S::PERMISSION_DENIED as i32 => ("java.lang.SecurityException", None, true, Some(E::SECURITY)),
        n if n == S::NOT_ENOUGH_DATA as i32 => ("android.os.ParcelFormatException", Some("Not enough data".into()), true, None),
        n if n == S::NO_INIT as i32 => ("java.lang.RuntimeException", Some("Not initialized".into()), true, None),
        n if n == S::ALREADY_EXISTS as i32 => ("java.lang.RuntimeException", Some("Item already exists".into()), true, None),
        n if n == S::DEAD_OBJECT as i32 => (
            if can_throw_remote { "android.os.DeadObjectException" } else { "java.lang.RuntimeException" },
            None, !can_throw_remote, None),
        n if n == S::UNKNOWN_TRANSACTION as i32 => ("java.lang.RuntimeException", Some("Unknown transaction code".into()), true, None),
        n if n == S::FAILED_TRANSACTION as i32 => {
            unsafe { native_framework_binder_proxy_log_error(code, size); }
            if can_throw_remote && size > 200 * 1024 {
                ("android.os.TransactionTooLargeException", Some(format!("data parcel size {size} bytes").into()), false, None)
            } else {
                (if can_throw_remote { "android.os.DeadObjectException" } else { "java.lang.RuntimeException" },
                    Some(("Transaction failed on small parcel; remote process probably died, but "
                    .to_owned() + "this could also be caused by running out of binder buffer space").into()),
                    !can_throw_remote, None)
            }
        }
        n if n == S::FDS_NOT_ALLOWED as i32 => ("java.lang.RuntimeException", Some("Not allowed to write file descriptors here".into()), true, None),
        n if n == S::UNEXPECTED_NULL as i32 => ("java.lang.NullPointerException", None, true, Some(E::NULL_POINTER)),
        n if n == -libc::EBADF => ("java.lang.RuntimeException", Some("Bad file descriptor".into()), true, None),
        n if n == -libc::ENFILE => ("java.lang.RuntimeException", Some("File table overflow".into()), true, None),
        n if n == -libc::EMFILE => ("java.lang.RuntimeException", Some("Too many open files".into()), true, None),
        n if n == -libc::EFBIG => ("java.lang.RuntimeException", Some("File too large".into()), true, None),
        n if n == -libc::ENOSPC => ("java.lang.RuntimeException", Some("No space left on device".into()), true, None),
        n if n == -libc::ESPIPE => ("java.lang.RuntimeException", Some("Illegal seek".into()), true, None),
        n if n == -libc::EROFS => ("java.lang.RuntimeException", Some("Read-only file system".into()), true, None),
        n if n == -libc::EMLINK => ("java.lang.RuntimeException", Some("Too many links".into()), true, None),
        _ => {
            unsafe { native_framework_binder_proxy_log_error(code, size); }
            let message = format!("Unknown binder error code. 0x{:x}", code as u32);
            (if can_throw_remote { "android.os.RemoteException" } else { "java.lang.RuntimeException" },
                Some(message.into()), !can_throw_remote, None)
        }
    };
    exception_status(code, size, class, message.as_deref(), runtime,
        code == S::NO_MEMORY as i32, encoding)
}

pub(crate) fn unlink_error(code: i32, message: &str) -> Status {
    exception_status(code, 0, "java.util.NoSuchElementException", Some(message), true, false, None)
}

fn exception_status(code: i32, size: i32, class: &'static str, message: Option<&str>,
    runtime: bool, java_error: bool, encoding: Option<ExceptionCode>) -> Status {
    // The message argument has been evaluated. Capture during the original constructor,
    // before materializing Throwable fields, while transact still retains both Parcels.
    let trace = unsafe { native_stack_trace_capture() };
    // This switch selected an original concrete constructor from the mature Binder status_t,
    // not an opaque caller diagnostic. Its Parcel encoding declares the selected catch facts.
    let membership = match encoding {
        Some(ExceptionCode::SECURITY) => CatchMembership::Security,
        Some(ExceptionCode::ILLEGAL_ARGUMENT) => CatchMembership::IllegalArgument,
        Some(ExceptionCode::NULL_POINTER) => CatchMembership::NullPointer,
        _ if !runtime && !java_error => CatchMembership::Exception,
        _ => CatchMembership::Other,
    };
    let description = Description::utf8(class, message).with_catch_membership(membership)
        .with_parcel_exception_code(encoding.map_or(0, |code| code as i8));
    let readout = match (runtime, java_error, description.code() == 0) {
        (_, true, true) => &ERROR, (_, true, false) => &ERROR_INCOMPLETE,
        (true, false, true) => &RUNTIME, (true, false, false) => &RUNTIME_INCOMPLETE,
        (false, false, true) => &OTHER, (false, false, false) => &OTHER_INCOMPLETE,
    };
    let original = unsafe { LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    // Only a true transport/unencodable status carries the raw status_t. Encodable unchecked
    // exceptions carry their actual Parcel exception code; no remote cause is inferred later.
    let status = match encoding {
        Some(encoding) => Status::new_exception_str(encoding, message),
        None => Status::from_raw_transaction_error(code, size),
    };
    status.with_local_exception(original)
}
