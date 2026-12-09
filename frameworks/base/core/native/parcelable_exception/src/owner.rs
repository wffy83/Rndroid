// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! core/java/android/os/ParcelableException.java and ExceptionUtils.wrap/unwrap.
//!
//! Holding table: failure / member / the same canonical Framework wrapper, its Core
//! fields and original nullable cause / final wrapper or independently escaped cause drop.
//! Parcel and decoder arguments are synchronous loans. There is no class loader, type
//! registry, extra DSO, Java inheritance wrapper or copied Throwable engine here.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_parcelable_exception;
#[cfg(not(native_framework_libcore))]
extern crate native_os_exceptions;
#[cfg(not(native_framework_libcore))]
extern crate native_package_manager_name_not_found_exception_sdk_owner;

use native_handler_runtime::CallbackFailure;
use crate::native_parcel_value_io::{Read, Write, parcelable};
use native_throwable_print_abi::{BorrowedException, Cause};
use native_throwable_sdk::{self as errors, CatchMembership};

/// Original wire declaration; used only when serializing the actual declaring value.
pub const CLASS_NAME: &str = "android.os.ParcelableException";
/// Same fixed wire name, without a fallible temporary String allocation.
pub const CLASS_NAME_UTF16: &[u16] = &[97, 110, 100, 114, 111, 105, 100, 46, 111, 115, 46,
    80, 97, 114, 99, 101, 108, 97, 98, 108, 101, 69, 120, 99, 101, 112, 116, 105, 111, 110];

/// Framework-owned Parcelable error; its shared fields remain in the original Core owner.
#[derive(Clone, Debug)]
pub struct ParcelableException {
    failure: CallbackFailure,
}
impl ParcelableException {
    /// RuntimeException(Throwable) captures first, then invokes the same cause.toString.
    /// Null is an initialized null cause and a null wrapper message.
    pub fn new(cause: Option<&CallbackFailure>) -> Result<Self, CallbackFailure> {
        use native_core_oj::native_throwable_text::platform_constructors::{
            exception_fields, ExceptionClass, ExceptionMessage,
        };
        let cause = match cause {
            Some(original) => errors::retained_cause(original).ok_or_else(|| original.clone())?,
            None => Cause { context: std::ptr::null_mut(), release: None, describe: None,
                print_stack: None, readout: BorrowedException::UNAVAILABLE },
        };
        let result = unsafe { exception_fields(ExceptionClass { name: CLASS_NAME,
            runtime: true, membership: CatchMembership::ParcelableException,
            parcel_code: -9, dead_system: false }, ExceptionMessage::CauseToString,
            Some(cause), true, true) };
        Ok(Self { failure: unsafe { errors::from_constructor(result) }?.into_callback_failure() })
    }
    /// Positive producer kind, never classification by a diagnostic class-name string.
    pub fn from_failure(original: &CallbackFailure) -> Option<Self> {
        errors::has_catch_membership(original, CatchMembership::ParcelableException)
            .then(|| Self { failure: original.clone() })
    }
    /// Transfers the same wrapper to the real catch/Binder/task boundary.
    pub fn into_failure(self) -> CallbackFailure { self.failure }
    /// Borrows the original wrapper, retaining its capture and complete cause ownership.
    pub fn failure(&self) -> &CallbackFailure { &self.failure }
    /// Original getCause. A null cause remains null, separate from unavailable readout.
    pub fn cause(&self) -> Result<Option<CallbackFailure>, CallbackFailure> {
        errors::get_cause_failure(&self.failure)
    }
    /// Original maybeRethrow, with a concrete typed producer predicate replacing Class.
    /// The returned Err is the SAME cause. A null cause fails at getCause().getClass().
    pub fn maybe_rethrow(&self, matches: impl FnOnce(&CallbackFailure) -> bool)
        -> Result<(), CallbackFailure> {
        let cause = self.cause()?.ok_or_else(errors::null_pointer_failure)?;
        if matches(&cause) { Err(cause) } else { Ok(()) }
    }
    /// No descriptors are stored in the original two-string value body.
    pub fn describe_contents(&self) -> i32 { 0 }
    /// Original instance writeToParcel: null cause fails before the first String write.
    pub fn write_to_parcel<P: Write + ?Sized>(&self, destination: &mut P, _flags: i32)
        -> Result<(), CallbackFailure> {
        let cause = self.cause()?.ok_or_else(errors::null_pointer_failure)?;
        write_cause(destination, &cause)
    }
}

/// Original static writeToParcel(Parcel, Throwable), not a wrapper/class header.
/// Writes the resolved class first, then the nullable UTF-16 message, preserving the
/// first write on any later failure. Unknown Native errors are not invented Throwables.
pub fn write_cause<P: Write + ?Sized>(destination: &mut P, original: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let readout = errors::borrowed_readout(original).ok_or_else(|| original.clone())?;
    let root = unsafe { readout.root() }.ok_or_else(|| original.clone())?;
    let description = unsafe { root.description.as_ref() }.ok_or_else(|| original.clone())?;
    let class = description.resolved_class_name().ok_or_else(|| original.clone())?;
    let mut name = Vec::new();
    name.try_reserve_exact(class.len()).map_err(|_| errors::out_of_memory_failure())?;
    name.extend(class.encode_utf16());
    destination.write_string(Some(&name)).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let message = description.nullable_message().map_err(|code| {
        if code == 2 { errors::out_of_memory_failure() } else { original.clone() }
    })?;
    destination.write_string(message).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original static readFromParcel. The two Strings are consumed before name validation
/// or the actual message constructor. Constructor failure is the original caught
/// InvocationTargetException path and therefore uses fallback, unlike Parcel read errors.
/// Only this wire decoder selects by an Android wire name. Local catch predicates always
/// consume actual producer kinds. Additional real senders extend their owner codec here;
/// no Java class discovery, initialization, reflection or registering factory exists.
pub fn read_cause<P: Read + ?Sized>(source: &mut P) -> Result<CallbackFailure, CallbackFailure> {
    let name = source.read_string().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let message = source.read_string().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let name = name.ok_or_else(errors::null_pointer_failure)?;
    if let Some(Ok(original)) = decode_message_constructor(&name, message.as_deref()) { return Ok(original); }
    let mut fallback = name;
    let suffix = message.as_deref().unwrap_or(&[110, 117, 108, 108]);
    let length = fallback.len().checked_add(2).and_then(|n| n.checked_add(suffix.len()))
        .filter(|n| *n <= i32::MAX as usize).ok_or_else(errors::out_of_memory_failure)?;
    fallback.try_reserve_exact(length - fallback.len()).map_err(|_| errors::out_of_memory_failure())?;
    fallback.extend_from_slice(&[58, 32]);
    fallback.extend_from_slice(suffix);
    let (units, length) = (fallback.as_ptr(), fallback.len());
    unsafe { errors::from_constructor(native_core_oj::native_throwable_sdk_owner::
        native_runtime_exception_sdk_new_message(units, length)) }
        .map(|value| value.into_callback_failure())
}

// Finite wire codec for paired Core scalar, OS, PM and SQLite message constructors.
// Further producer owners remain their own porting obligations; there is no class
// discovery or inference for local catch. Non-Throwable names
// (including FileOutputStream from CTS CVE65281159) never call any constructor.
fn decode_message_constructor(name: &[u16], message: Option<&[u16]>)
    -> Option<Result<CallbackFailure, CallbackFailure>> {
    use native_core_oj::native_throwable_sdk_owner as core;
    let matches = |value: &str| name.iter().copied().eq(value.encode_utf16());
    let (units, length) = message.map_or((std::ptr::null(), 0), |v| (v.as_ptr(), v.len()));
    if let Some(kind) = native_sqlite_error_class::DatabaseExceptionClass::from_parcel_name(name) {
        return Some(unsafe { native_sqlite_error_class::exception_fields(kind, message, None,
            native_core_oj::native_throwable_text::platform_constructors::exception_fields) });
    }
    let result = unsafe {
        if matches("java.io.IOException") { core::native_io_exception_sdk_new_message(units, length) }
        else if matches("java.io.FileNotFoundException") { core::native_file_not_found_exception_sdk_new_message(units, length) }
        else if matches("java.io.EOFException") { core::eof_exception_message(message) }
        else if matches("java.io.SyncFailedException") { core::native_sync_failed_exception_sdk_new_message(units, length) }
        else if matches("java.io.UTFDataFormatException") { core::native_utf_data_format_exception_sdk_new_message(units, length) }
        else if matches("java.lang.RuntimeException") { core::native_runtime_exception_sdk_new_message(units, length) }
        else if matches("java.lang.IllegalArgumentException") { core::native_illegal_argument_exception_sdk_new_message(units, length) }
        else if matches("java.lang.IllegalStateException") { core::native_illegal_state_exception_sdk_new_message(units, length) }
        else if matches("java.lang.NullPointerException") { core::native_null_pointer_exception_sdk_new_message(units, length) }
        else if matches("java.lang.SecurityException") { core::native_security_exception_sdk_new_message(units, length) }
        else if matches("java.lang.UnsupportedOperationException") { core::native_unsupported_operation_exception_sdk_new_message(units, length) }
        else if matches("java.lang.OutOfMemoryError") { core::native_out_of_memory_error_sdk_new_message(units, length) }
        else if matches("java.lang.ClassCastException") { core::native_class_cast_exception_sdk_new_message(units, length) }
        else if matches("java.lang.NumberFormatException") { core::native_number_format_exception_sdk_new_message(units, length) }
        else if matches("java.lang.ArithmeticException") { core::native_arithmetic_exception_sdk_new_message(units, length) }
        else if matches("java.lang.NegativeArraySizeException") { core::native_negative_array_size_exception_sdk_new_message(units, length) }
        else if matches("java.lang.ArrayIndexOutOfBoundsException") { core::native_array_index_out_of_bounds_exception_sdk_new_message(units, length) }
        else if matches("java.lang.StringIndexOutOfBoundsException") { core::native_string_index_out_of_bounds_exception_sdk_new_message(units, length) }
        else if matches("java.lang.IndexOutOfBoundsException") { core::native_index_out_of_bounds_exception_sdk_new_message(units, length) }
        else if matches("java.lang.IllegalMonitorStateException") { core::illegal_monitor_state(message) }
        else if matches("java.lang.Error") { core::error_message(message) }
        else if matches("java.lang.LinkageError") { core::native_linkage_error_sdk_new_message(units, length) }
        else if matches("java.lang.UnsatisfiedLinkError") { core::unsatisfied_link_error_string(message) }
        else if matches("java.lang.InternalError") { core::internal_error_message(message) }
        else if matches("java.net.ProtocolException") { core::native_protocol_exception_sdk_new_message(units, length) }
        else if matches("java.util.concurrent.CancellationException") { core::native_cancellation_exception_sdk_new_message(units, length) }
        else if matches("java.util.MissingFormatArgumentException") { core::native_missing_format_argument_exception_sdk_new(units, length) }
        else if matches("java.util.ConcurrentModificationException") {
            return Some(errors::runtime_exception_declared("java.util.ConcurrentModificationException", message).map(|value| value.into_callback_failure()));
        }
        else if matches("java.util.NoSuchElementException") {
            return Some(errors::runtime_exception_declared("java.util.NoSuchElementException", message).map(|value| value.into_callback_failure()));
        }
        else if matches("java.util.concurrent.RejectedExecutionException") {
            return Some(errors::runtime_exception_declared("java.util.concurrent.RejectedExecutionException", message).map(|value| value.into_callback_failure()));
        }
        else if matches("java.lang.InterruptedException") {
            return Some(errors::exception_message(message, Some("java.lang.InterruptedException")).map(|value| value.into_callback_failure()));
        }
        else if matches("java.util.concurrent.TimeoutException") {
            return Some(errors::exception_message(message, Some("java.util.concurrent.TimeoutException")).map(|value| value.into_callback_failure()));
        }
        else if matches("java.time.DateTimeException") { core::date_time_message(message) }
        else if matches("android.content.pm.PackageManager$NameNotFoundException") {
            return Some(crate::native_package_manager_name_not_found_exception_sdk_owner::with_message(message));
        }
        else if matches("android.util.AndroidException") {
            return Some(crate::native_os_exceptions::android_exception::AndroidException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.util.AndroidRuntimeException") {
            return Some(crate::native_os_exceptions::android_runtime_exception::AndroidRuntimeException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.BadParcelableException") {
            return Some(crate::native_os_exceptions::bad_parcelable_exception::BadParcelableException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.ParcelFormatException") {
            return Some(crate::native_os_exceptions::parcel_format_exception::ParcelFormatException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.RemoteException") {
            return Some(crate::native_os_exceptions::remote_exception::RemoteException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.DeadObjectException") {
            return Some(crate::native_os_exceptions::dead_object_exception::DeadObjectException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.TransactionTooLargeException") {
            return Some(crate::native_os_exceptions::transaction_too_large_exception::TransactionTooLargeException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.FileUriExposedException") {
            return Some(crate::native_os_exceptions::file_uri_exposed_exception::FileUriExposedException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.OperationCanceledException") {
            return Some(crate::native_os_exceptions::operation_canceled_exception::OperationCanceledException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.util.Base64DataException") {
            return Some(crate::native_os_exceptions::base64_data_exception::Base64DataException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.util.MalformedJsonException") {
            return Some(crate::native_os_exceptions::malformed_json_exception::MalformedJsonException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.util.NoSuchPropertyException") {
            // The accepted Property batch folds this declaration into the same Core
            // Runtime constructor; no retired per-class Framework shell is restored.
            return Some(errors::runtime_exception_declared("android.util.NoSuchPropertyException", message)
                .map(|value| value.into_callback_failure()));
        }
        else if matches("android.util.TimeFormatException") {
            return Some(crate::native_os_exceptions::time_format_exception::TimeFormatException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.util.SuperNotCalledException") {
            return Some(crate::native_os_exceptions::super_not_called_exception::SuperNotCalledException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.LimitExceededException") {
            return Some(crate::native_os_exceptions::limit_exceeded_exception::LimitExceededException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.os.RemoteMailException") {
            return Some(crate::native_os_exceptions::remote_mail_exception::RemoteMailException::with_message(message).map(|value| value.into_failure()));
        }
        else if matches("android.view.WindowManager$InvalidDisplayException") {
            // This existing Native producer's public String constructor adds no fields
            // beyond the same canonical Runtime message, including a null message.
            return Some(errors::runtime_exception_declared("android.view.WindowManager$InvalidDisplayException", message)
                .map(|value| value.into_callback_failure()));
        }
        else if matches("java.lang.Throwable") { return Some(errors::throwable_message(message).map(|v| v.into_callback_failure())); }
        else if matches("java.lang.Exception") { return Some(errors::exception_message(message, None).map(|v| v.into_callback_failure())); }
        else { return None; }
    };
    Some(unsafe { errors::from_constructor(result) }.map(|value| value.into_callback_failure()))
}

/// Original static CREATOR, with no mutable state or reflective class cache.
pub const CREATOR: Creator = Creator;
/// Stateless original Creator declaration; arrays own nullable wrapper slots.
pub struct Creator;
impl Creator {
    /// Reads the cause body before constructing the wrapper and its own capture/message.
    pub fn create_from_parcel<P: Read + ?Sized>(&self, source: &mut P)
        -> Result<ParcelableException, CallbackFailure> {
        let cause = read_cause(source)?;
        ParcelableException::new(Some(&cause))
    }
    /// Original reference-array allocation, including negative-size failure.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<ParcelableException>>, CallbackFailure> {
        if size < 0 { return Err(errors::negative_array_size_message(None)); }
        let mut values = Vec::new();
        values.try_reserve_exact(size as usize).map_err(|_| errors::out_of_memory_failure())?;
        values.resize_with(size as usize, || None);
        Ok(values)
    }
}
impl<P: Write + ?Sized> parcelable::Parcelable<P> for ParcelableException {
    type Error = CallbackFailure;
    fn describe_contents(&self) -> Result<i32, Self::Error> { Ok(0) }
    fn write_to_parcel(&self, destination: &mut P, flags: i32) -> Result<(), Self::Error> {
        ParcelableException::write_to_parcel(self, destination, flags)
    }
}
impl<P: Read + ?Sized> parcelable::Creator<P> for Creator {
    type Value = ParcelableException;
    type Array = Vec<Option<ParcelableException>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut P) -> Result<Self::Value, Self::Error> {
        Creator::create_from_parcel(self, source)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> { Creator::new_array(self, size) }
}

/// ExceptionUtils.wrap throws at entry; it never returns a successful RuntimeException.
pub fn wrap(original: Option<&CallbackFailure>) -> Result<std::convert::Infallible, CallbackFailure> {
    Err(match ParcelableException::new(original) { Ok(value) => value.into_failure(), Err(error) => error })
}
/// Original maybeUnwrapIOException: only a real ParcelableException is inspected.
pub fn maybe_unwrap_io(original: Option<&CallbackFailure>) -> Result<(), CallbackFailure> {
    let Some(original) = original else { return Ok(()); };
    match ParcelableException::from_failure(original) {
        Some(wrapper) => wrapper.maybe_rethrow(|cause| errors::has_catch_membership(cause, CatchMembership::IOException)),
        None => Ok(()),
    }
}
