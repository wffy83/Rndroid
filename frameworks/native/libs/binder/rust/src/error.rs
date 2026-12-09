/*
 * Copyright (C) 2020 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

use crate::binder::AsNative;
use crate::sys;

use std::error;
use std::ffi::{CStr, CString};
use std::fmt::{Debug, Display, Formatter, Result as FmtResult};
use std::result;

pub use sys::binder_status_t as status_t;

/// Low-level status codes from Android `libutils`.
// All error codes are negative integer values. Derived from the anonymous enum
// in utils/Errors.h
pub use sys::android_c_interface_StatusCode as StatusCode;

/// A specialized [`Result`](result::Result) for binder operations.
pub type Result<T> = result::Result<T, StatusCode>;

/// Convert a low-level status code into an empty result.
///
/// An OK status is converted into an `Ok` result, any other status is converted
/// into an `Err` result holding the status code.
pub fn status_result(status: status_t) -> Result<()> {
    match parse_status_code(status) {
        StatusCode::OK => Ok(()),
        e => Err(e),
    }
}

fn parse_status_code(code: i32) -> StatusCode {
    match code {
        e if e == StatusCode::OK as i32 => StatusCode::OK,
        e if e == StatusCode::NO_MEMORY as i32 => StatusCode::NO_MEMORY,
        e if e == StatusCode::INVALID_OPERATION as i32 => StatusCode::INVALID_OPERATION,
        e if e == StatusCode::BAD_VALUE as i32 => StatusCode::BAD_VALUE,
        e if e == StatusCode::BAD_TYPE as i32 => StatusCode::BAD_TYPE,
        e if e == StatusCode::NAME_NOT_FOUND as i32 => StatusCode::NAME_NOT_FOUND,
        e if e == StatusCode::PERMISSION_DENIED as i32 => StatusCode::PERMISSION_DENIED,
        e if e == StatusCode::NO_INIT as i32 => StatusCode::NO_INIT,
        e if e == StatusCode::ALREADY_EXISTS as i32 => StatusCode::ALREADY_EXISTS,
        e if e == StatusCode::DEAD_OBJECT as i32 => StatusCode::DEAD_OBJECT,
        e if e == StatusCode::FAILED_TRANSACTION as i32 => StatusCode::FAILED_TRANSACTION,
        e if e == StatusCode::BAD_INDEX as i32 => StatusCode::BAD_INDEX,
        e if e == StatusCode::NOT_ENOUGH_DATA as i32 => StatusCode::NOT_ENOUGH_DATA,
        e if e == StatusCode::WOULD_BLOCK as i32 => StatusCode::WOULD_BLOCK,
        e if e == StatusCode::TIMED_OUT as i32 => StatusCode::TIMED_OUT,
        e if e == StatusCode::UNKNOWN_TRANSACTION as i32 => StatusCode::UNKNOWN_TRANSACTION,
        e if e == StatusCode::FDS_NOT_ALLOWED as i32 => StatusCode::FDS_NOT_ALLOWED,
        e if e == StatusCode::UNEXPECTED_NULL as i32 => StatusCode::UNEXPECTED_NULL,
        _ => StatusCode::UNKNOWN_ERROR,
    }
}

pub use sys::android_c_interface_ExceptionCode as ExceptionCode;

fn parse_exception_code(code: i32) -> ExceptionCode {
    match code {
        e if e == ExceptionCode::NONE as i32 => ExceptionCode::NONE,
        e if e == ExceptionCode::SECURITY as i32 => ExceptionCode::SECURITY,
        e if e == ExceptionCode::BAD_PARCELABLE as i32 => ExceptionCode::BAD_PARCELABLE,
        e if e == ExceptionCode::ILLEGAL_ARGUMENT as i32 => ExceptionCode::ILLEGAL_ARGUMENT,
        e if e == ExceptionCode::NULL_POINTER as i32 => ExceptionCode::NULL_POINTER,
        e if e == ExceptionCode::ILLEGAL_STATE as i32 => ExceptionCode::ILLEGAL_STATE,
        e if e == ExceptionCode::NETWORK_MAIN_THREAD as i32 => ExceptionCode::NETWORK_MAIN_THREAD,
        e if e == ExceptionCode::UNSUPPORTED_OPERATION as i32 => {
            ExceptionCode::UNSUPPORTED_OPERATION
        }
        e if e == ExceptionCode::SERVICE_SPECIFIC as i32 => ExceptionCode::SERVICE_SPECIFIC,
        _ => ExceptionCode::TRANSACTION_FAILED,
    }
}

// Safety: `Status` always contains a owning pointer to a valid `AStatus`. The
// lifetime of the contained pointer is the same as the `Status` object.
/// High-level binder status object that encapsulates a standard way to keep
/// track of and chain binder errors along with service specific errors.
///
/// Used in AIDL transactions to represent failed transactions.
pub struct Status(*mut sys::AStatus, Option<i32>, Option<LocalException>, Option<i32>);

/// Identity of an exception representation whose owner needs to recover it from a local Status.
/// The owner provides one static marker for each private representation.
#[derive(Default)]
pub struct LocalExceptionClass {
    _identity: std::sync::atomic::AtomicU8,
}

impl LocalExceptionClass {
    /// Creates addressable storage for a static owner marker.
    pub const fn new() -> Self {
        Self { _identity: std::sync::atomic::AtomicU8::new(0) }
    }
}

/// Original exception reference carried by a same-process interface call. Binder neither
/// interprets its runtime readout nor serializes process pointers into a Parcel. A remote
/// return still requires the Framework's original exception reconstruction at its own boundary.
#[repr(C)]
pub struct LocalException {
    object: *mut std::ffi::c_void,
    readout: *const std::ffi::c_void,
    retain: unsafe extern "C" fn(*mut std::ffi::c_void),
    release: unsafe extern "C" fn(*mut std::ffi::c_void),
    class: *const std::ffi::c_void,
}
// The constructor requires immutable Send+Sync original state and resident operations.
unsafe impl Send for LocalException {}
unsafe impl Sync for LocalException {}
impl LocalException {
    /// # Safety
    /// Transfers one non-null original immutable exception reference. readout is null (not
    /// provided), or the Native Framework Throwable LocalExceptionReadout C-ABI table from
    /// libcore's throwable print ABI, alive until final release. It must describe this exact
    /// object, not an unrelated opaque schema. Binder itself never reads it or depends on
    /// libcore's owner/library. Lifetime callbacks must be pure,
    /// infallible, non-reentrant and non-unwinding; all fields/operations must be Send+Sync.
    /// This is not an arbitrary payload registry or permission to replace the exception owner.
    pub unsafe fn from_owned(object: *mut std::ffi::c_void, readout: *const std::ffi::c_void,
        retain: unsafe extern "C" fn(*mut std::ffi::c_void),
        release: unsafe extern "C" fn(*mut std::ffi::c_void)) -> Self {
        assert!(!object.is_null());
        Self { object, readout, retain, release, class: std::ptr::null() }
    }
    /// Attaches the producer's local representation identity to this exception.
    ///
    /// # Safety
    /// The producer must issue this exception with the exact data layout and owner
    /// defined by the marker. It must remain true for the entire lease.
    pub unsafe fn with_class(mut self, class: &'static LocalExceptionClass) -> Self {
        self.class = std::ptr::from_ref(class).cast();
        self
    }
    /// Borrows the original object only if its owner supplied this exact static marker.
    pub fn object_with_class(&self, class: &'static LocalExceptionClass) -> Option<*mut std::ffi::c_void> {
        (self.class == std::ptr::from_ref(class).cast()).then_some(self.object)
    }
    /// Borrow the original identity, protected by this reference's lifetime.
    pub fn object(&self) -> *mut std::ffi::c_void { self.object }
    /// Borrow the original runtime's readout; only that runtime may interpret this ABI.
    pub fn readout(&self) -> *const std::ffi::c_void { self.readout }
    /// Transfers this reference to the original runtime, including its unchanged identity and
    /// lifetime operations. The receiver must release exactly once after its borrowed reads.
    pub fn into_raw_parts(self) -> (*mut std::ffi::c_void, *const std::ffi::c_void,
        unsafe extern "C" fn(*mut std::ffi::c_void), unsafe extern "C" fn(*mut std::ffi::c_void)) {
        let value = std::mem::ManuallyDrop::new(self);
        (value.object, value.readout, value.retain, value.release)
    }
}
impl Clone for LocalException {
    fn clone(&self) -> Self {
        unsafe { (self.retain)(self.object); }
        Self { object: self.object, readout: self.readout, retain: self.retain, release: self.release,
            class: self.class }
    }
}
impl Drop for LocalException {
    fn drop(&mut self) { unsafe { (self.release)(self.object); } }
}

// Safety: The `AStatus` that the `Status` points to must have an entirely thread-safe API for the
// duration of the `Status` object's lifetime. We ensure this by not allowing mutation of a `Status`
// in Rust, and the NDK API says we're the owner of our `AStatus` objects so outside code should not
// be mutating them underneath us.
unsafe impl Sync for Status {}

// Safety: `Status` always contains an owning pointer to a global, immutable, interned `AStatus`.
// A thread-local `AStatus` would not be valid.
unsafe impl Send for Status {}

fn to_cstring<T: AsRef<str>>(message: T) -> Option<CString> {
    CString::new(message.as_ref()).ok()
}

impl Status {
    /// Adopt an owned original NDK status, retaining already-captured platform transport
    /// information and request size without reconstructing any native exception fields.
    ///
    /// # Safety
    /// `status` is a non-null AStatus allocation transferred exactly once. Its original
    /// C++ fields are immutable; the normal AStatus_delete owner releases it on Drop.
    pub unsafe fn from_owned_ndk_status(status: *mut std::ffi::c_void,
        raw_transaction: i32, request_size: Option<i32>) -> Self {
        assert!(!status.is_null());
        Self(status.cast(), request_size, None, Some(raw_transaction))
    }

    /// Carry the original local exception without changing NDK status fields or wire format.
    pub fn with_local_exception(mut self, exception: LocalException) -> Self {
        assert!(!self.is_ok(), "a successful return cannot carry a thrown exception");
        self.2 = Some(exception);
        self
    }
    /// Original same-process exception, if provided by its actual producer. Absence is not
    /// evidence for a Throwable class, an empty stack or a successful exception readout.
    pub fn local_exception(&self) -> Option<&LocalException> { self.2.as_ref() }

    /// Reconstruct already-parsed NDK Status getter fields across an in-process C ABI.
    /// This uses the same NDK enum parsing as this owner, not a Framework-local error policy.
    /// Request size is local proxy information and must come from an actual captured request.
    /// Preserve the supplied transport field, including raw_transaction_error from a paired
    /// platform caller. This cannot restore a value already pruned by an upstream NDK getter.
    pub fn from_ndk_fields(exception: i32, transaction: i32, service_specific: i32,
        message: Option<&str>, request_size: Option<i32>) -> Self {
        match parse_exception_code(exception) {
            ExceptionCode::TRANSACTION_FAILED => {
                let mut status = Self::from(transaction);
                status.1 = request_size;
                status.3 = Some(transaction);
                status
            }
            ExceptionCode::SERVICE_SPECIFIC =>
                Self::new_service_specific_error_str(service_specific, message),
            exception => Self::new_exception_str(exception, message),
        }
    }

    /// Retain the size of the actual submitted request with a transport failure.
    /// This is local diagnostic/Framework dispatch information, not part of the
    /// AStatus wire format; received service exceptions have no request size.
    pub fn from_transaction_error(code: StatusCode, request_size: i32) -> Self {
        let mut status = Self::from(code);
        status.1 = Some(request_size);
        status
    }

    /// Preserve a platform Binder transaction's actual status_t before NDK enum pruning.
    /// This is local transport metadata, not a Java exception classification or wire extension.
    pub fn from_raw_transaction_error(code: i32, request_size: i32) -> Self {
        let mut status = Self::from(code);
        status.1 = Some(request_size);
        status.3 = Some(code);
        status
    }

    /// Original transport code if supplied by a platform ingress; otherwise the available NDK
    /// code. Never reconstructs a code already pruned by an upstream conversion.
    pub fn raw_transaction_error(&self) -> i32 {
        self.3.unwrap_or_else(|| self.transaction_error() as i32)
    }

    /// Actual submitted request size, when this status came from a local proxy's
    /// failed transaction. Never estimates the size from method arguments.
    pub fn transaction_request_size(&self) -> Option<i32> {
        self.1
    }

    /// Android Framework BinderProxy's large-transaction failure classification.
    /// The original NDK status and its wire representation are not changed.
    pub fn is_transaction_too_large(&self) -> bool {
        self.transaction_error() == StatusCode::FAILED_TRANSACTION
            && self.1.map_or(false, |size| size > 200 * 1024)
    }

    /// Android Framework BinderProxy's dead-object failure classification,
    /// including FAILED_TRANSACTION on a known small request. Missing request
    /// information must not be replaced with a size estimate or zero.
    pub fn is_dead_object(&self) -> bool {
        self.transaction_error() == StatusCode::DEAD_OBJECT
            || (self.transaction_error() == StatusCode::FAILED_TRANSACTION
                && self.1.map_or(false, |size| size <= 200 * 1024))
    }

    /// Whether a represented transport status follows Framework BinderProxy's checked
    /// RemoteException branch (canThrowRemoteException=true). Service exceptions are not
    /// transport failures. Raw codes outside the NDK status enumeration are pruned upstream;
    /// this method cannot reconstruct those lost codes or claim to classify them.
    pub fn is_remote_transport_failure(&self) -> bool {
        matches!(self.transaction_error(),
            StatusCode::DEAD_OBJECT | StatusCode::FAILED_TRANSACTION
                | StatusCode::WOULD_BLOCK | StatusCode::TIMED_OUT)
    }

    /// Create a status object representing a successful transaction.
    pub fn ok() -> Self {
        let ptr = unsafe {
            // Safety: `AStatus_newOk` always returns a new, heap allocated
            // pointer to an `ASTatus` object, so we know this pointer will be
            // valid.
            //
            // Rust takes ownership of the returned pointer.
            sys::AStatus_newOk()
        };
        Self(ptr, None, None, None)
    }

    /// Create a status object from a service specific error
    pub fn new_service_specific_error(err: i32, message: Option<&CStr>) -> Status {
        let ptr = if let Some(message) = message {
            unsafe {
                // Safety: Any i32 is a valid service specific error for the
                // error code parameter. We construct a valid, null-terminated
                // `CString` from the message, which must be a valid C-style
                // string to pass as the message. This function always returns a
                // new, heap allocated pointer to an `AStatus` object, so we
                // know the returned pointer will be valid.
                //
                // Rust takes ownership of the returned pointer.
                sys::AStatus_fromServiceSpecificErrorWithMessage(err, message.as_ptr())
            }
        } else {
            unsafe {
                // Safety: Any i32 is a valid service specific error for the
                // error code parameter. This function always returns a new,
                // heap allocated pointer to an `AStatus` object, so we know the
                // returned pointer will be valid.
                //
                // Rust takes ownership of the returned pointer.
                sys::AStatus_fromServiceSpecificError(err)
            }
        };
        Self(ptr, None, None, None)
    }

    /// Creates a status object from a service specific error.
    pub fn new_service_specific_error_str<T: AsRef<str>>(err: i32, message: Option<T>) -> Status {
        Self::new_service_specific_error(err, message.and_then(to_cstring).as_deref())
    }

    /// Create a status object from an exception code
    pub fn new_exception(exception: ExceptionCode, message: Option<&CStr>) -> Status {
        if let Some(message) = message {
            let ptr = unsafe {
                sys::AStatus_fromExceptionCodeWithMessage(exception as i32, message.as_ptr())
            };
            Self(ptr, None, None, None)
        } else {
            exception.into()
        }
    }

    /// Creates a status object from an exception code and message.
    pub fn new_exception_str<T: AsRef<str>>(
        exception: ExceptionCode,
        message: Option<T>,
    ) -> Status {
        Self::new_exception(exception, message.and_then(to_cstring).as_deref())
    }

    /// Create a status object from a raw `AStatus` pointer.
    ///
    /// # Safety
    ///
    /// This constructor is safe iff `ptr` is a valid pointer to an `AStatus`.
    pub(crate) unsafe fn from_ptr(ptr: *mut sys::AStatus) -> Self {
        Self(ptr, None, None, None)
    }

    /// Returns `true` if this status represents a successful transaction.
    pub fn is_ok(&self) -> bool {
        unsafe {
            // Safety: `Status` always contains a valid `AStatus` pointer, so we
            // are always passing a valid pointer to `AStatus_isOk` here.
            sys::AStatus_isOk(self.as_native())
        }
    }

    /// Returns a description of the status.
    pub fn get_description(&self) -> String {
        let description_ptr = unsafe {
            // Safety: `Status` always contains a valid `AStatus` pointer, so we
            // are always passing a valid pointer to `AStatus_getDescription`
            // here.
            //
            // `AStatus_getDescription` always returns a valid pointer to a null
            // terminated C string. Rust is responsible for freeing this pointer
            // via `AStatus_deleteDescription`.
            sys::AStatus_getDescription(self.as_native())
        };
        let description = unsafe {
            // Safety: `AStatus_getDescription` always returns a valid C string,
            // which can be safely converted to a `CStr`.
            CStr::from_ptr(description_ptr)
        };
        let description = description.to_string_lossy().to_string();
        unsafe {
            // Safety: `description_ptr` was returned from
            // `AStatus_getDescription` above, and must be freed via
            // `AStatus_deleteDescription`. We must not access the pointer after
            // this call, so we copy it into an owned string above and return
            // that string.
            sys::AStatus_deleteDescription(description_ptr);
        }
        description
    }

    /// Returns the unformatted message carried by the underlying `AStatus`.
    ///
    /// This is intentionally distinct from [`get_description`](Self::get_description): the
    /// latter adds NDK exception/status formatting, while this accessor preserves the message
    /// field supplied by the Native status producer. The NDK `AStatus` representation has an
    /// always-present string field, so an absent producer message and an explicit empty message
    /// are both represented by an empty result.
    pub fn exception_message(&self) -> String {
        let message = unsafe {
            // Safety: `Status` owns a valid AStatus and AStatus_getMessage returns the status'
            // immutable, NUL-terminated message for the lifetime of that status.
            CStr::from_ptr(sys::AStatus_getMessage(self.as_native()))
        };
        message.to_string_lossy().into_owned()
    }

    /// Returns the exception code of the status.
    pub fn exception_code(&self) -> ExceptionCode {
        let code = unsafe {
            // Safety: `Status` always contains a valid `AStatus` pointer, so we
            // are always passing a valid pointer to `AStatus_getExceptionCode`
            // here.
            sys::AStatus_getExceptionCode(self.as_native())
        };
        parse_exception_code(code)
    }

    /// Return a status code representing a transaction failure, or
    /// `StatusCode::OK` if there was no transaction failure.
    ///
    /// If this method returns `OK`, the status may still represent a different
    /// exception or a service specific error. To find out if this transaction
    /// as a whole is okay, use [`is_ok`](Self::is_ok) instead.
    pub fn transaction_error(&self) -> StatusCode {
        let code = unsafe {
            // Safety: `Status` always contains a valid `AStatus` pointer, so we
            // are always passing a valid pointer to `AStatus_getStatus` here.
            sys::AStatus_getStatus(self.as_native())
        };
        parse_status_code(code)
    }

    /// Return a service specific error if this status represents one.
    ///
    /// This function will only ever return a non-zero result if
    /// [`exception_code`](Self::exception_code) returns
    /// `ExceptionCode::SERVICE_SPECIFIC`. If this function returns 0, the
    /// status object may still represent a different exception or status. To
    /// find out if this transaction as a whole is okay, use
    /// [`is_ok`](Self::is_ok) instead.
    pub fn service_specific_error(&self) -> i32 {
        unsafe {
            // Safety: `Status` always contains a valid `AStatus` pointer, so we
            // are always passing a valid pointer to
            // `AStatus_getServiceSpecificError` here.
            sys::AStatus_getServiceSpecificError(self.as_native())
        }
    }

    /// Calls `op` if the status was ok, otherwise returns an `Err` value of
    /// `self`.
    pub fn and_then<T, F>(self, op: F) -> result::Result<T, Status>
    where
        F: FnOnce() -> result::Result<T, Status>,
    {
        <result::Result<(), Status>>::from(self)?;
        op()
    }
}

impl error::Error for Status {}

impl Display for Status {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        f.write_str(&self.get_description())
    }
}

impl Debug for Status {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        f.write_str(&self.get_description())
    }
}

impl PartialEq for Status {
    fn eq(&self, other: &Status) -> bool {
        let self_code = self.exception_code();
        let other_code = other.exception_code();

        match (self_code, other_code) {
            (ExceptionCode::NONE, ExceptionCode::NONE) => true,
            (ExceptionCode::TRANSACTION_FAILED, ExceptionCode::TRANSACTION_FAILED) => {
                self.raw_transaction_error() == other.raw_transaction_error()
                    && self.get_description() == other.get_description()
            }
            (ExceptionCode::SERVICE_SPECIFIC, ExceptionCode::SERVICE_SPECIFIC) => {
                self.service_specific_error() == other.service_specific_error()
                    && self.get_description() == other.get_description()
            }
            (e1, e2) => e1 == e2 && self.get_description() == other.get_description(),
        }
    }
}

impl Eq for Status {}

impl From<StatusCode> for Status {
    fn from(status: StatusCode) -> Status {
        (status as status_t).into()
    }
}

impl From<status_t> for Status {
    fn from(status: status_t) -> Status {
        let ptr = unsafe {
            // Safety: `AStatus_fromStatus` expects any `status_t` integer, so
            // this is a safe FFI call. Unknown values will be coerced into
            // UNKNOWN_ERROR.
            sys::AStatus_fromStatus(status)
        };
        Self(ptr, None, None, None)
    }
}

impl From<ExceptionCode> for Status {
    fn from(code: ExceptionCode) -> Status {
        let ptr = unsafe {
            // Safety: `AStatus_fromExceptionCode` expects any
            // `binder_exception_t` (i32) integer, so this is a safe FFI call.
            // Unknown values will be coerced into EX_TRANSACTION_FAILED.
            sys::AStatus_fromExceptionCode(code as i32)
        };
        Self(ptr, None, None, None)
    }
}

// TODO: impl Try for Status when try_trait is stabilized
// https://github.com/rust-lang/rust/issues/42327
impl From<Status> for result::Result<(), Status> {
    fn from(status: Status) -> result::Result<(), Status> {
        if status.is_ok() {
            Ok(())
        } else {
            Err(status)
        }
    }
}

impl From<Status> for status_t {
    fn from(status: Status) -> status_t {
        status.transaction_error() as status_t
    }
}

impl Drop for Status {
    fn drop(&mut self) {
        unsafe {
            // Safety: `Status` manages the lifetime of its inner `AStatus`
            // pointee, so we need to delete it here. We know that the pointer
            // will be valid here since `Status` always contains a valid pointer
            // while it is alive.
            sys::AStatus_delete(self.0);
        }
    }
}

/// # Safety
///
/// `Status` always contains a valid pointer to an `AStatus` object, so we can
/// trivially convert it to a correctly-typed raw pointer.
///
/// Care must be taken that the returned pointer is only dereferenced while the
/// `Status` object is still alive.
unsafe impl AsNative<sys::AStatus> for Status {
    fn as_native(&self) -> *const sys::AStatus {
        self.0
    }

    fn as_native_mut(&mut self) -> *mut sys::AStatus {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_failure_retains_its_own_request_size() {
        let small = Status::from_transaction_error(StatusCode::FAILED_TRANSACTION, 200 * 1024);
        let large = Status::from_transaction_error(StatusCode::FAILED_TRANSACTION, 200 * 1024 + 1);
        assert_eq!(small.transaction_request_size(), Some(200 * 1024));
        assert_eq!(large.transaction_request_size(), Some(200 * 1024 + 1));
        assert_eq!(small.transaction_error(), StatusCode::FAILED_TRANSACTION);
        assert_eq!(large.transaction_error(), StatusCode::FAILED_TRANSACTION);
        assert!(small.is_dead_object());
        assert!(small.is_remote_transport_failure());
        assert!(large.is_remote_transport_failure());
        assert!(Status::from(StatusCode::WOULD_BLOCK).is_remote_transport_failure());
        assert!(Status::from(StatusCode::TIMED_OUT).is_remote_transport_failure());
        assert!(!Status::from(StatusCode::PERMISSION_DENIED).is_remote_transport_failure());
        assert!(!Status::from(StatusCode::BAD_VALUE).is_remote_transport_failure());
        assert!(!Status::from(ExceptionCode::SECURITY).is_remote_transport_failure());
        assert!(!Status::new_service_specific_error(1, None).is_remote_transport_failure());
        assert!(!small.is_transaction_too_large());
        assert!(large.is_transaction_too_large());
        assert!(!large.is_dead_object());
        for original in [&small, &large] {
            let copied = Status::from_ndk_fields(original.exception_code() as i32,
                original.transaction_error() as i32, original.service_specific_error(), None,
                original.transaction_request_size());
            assert_eq!(copied.transaction_request_size(), original.transaction_request_size());
            assert_eq!(copied.is_dead_object(), original.is_dead_object());
            assert_eq!(copied.is_transaction_too_large(), original.is_transaction_too_large());
        }
    }

    #[test]
    fn unknown_request_size_is_not_a_small_transaction() {
        let unknown = Status::from(StatusCode::FAILED_TRANSACTION);
        assert_eq!(unknown.transaction_request_size(), None);
        assert!(!unknown.is_dead_object());
        assert!(!unknown.is_transaction_too_large());
        assert!(Status::from(StatusCode::DEAD_OBJECT).is_dead_object());
        assert!(!Status::ok().is_dead_object());
        let copied = Status::from_ndk_fields(unknown.exception_code() as i32,
            unknown.transaction_error() as i32, 0, None, None);
        assert_eq!(copied.transaction_request_size(), None);
        assert!(!copied.is_dead_object());
        assert!(!copied.is_transaction_too_large());
    }

    #[test]
    fn make_service_specific_error() {
        let status = Status::new_service_specific_error_str(-42, Some("message"));

        assert!(!status.is_ok());
        assert_eq!(status.exception_code(), ExceptionCode::SERVICE_SPECIFIC);
        assert_eq!(status.service_specific_error(), -42);
        assert_eq!(
            status.get_description(),
            "Status(-8, EX_SERVICE_SPECIFIC): '-42: message'".to_string()
        );
        let copied = Status::from_ndk_fields(status.exception_code() as i32,
            status.transaction_error() as i32, -42, Some("message"), None);
        assert_eq!(copied, status);
    }

    #[test]
    fn make_exception() {
        let status = Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some("message"));

        assert!(!status.is_ok());
        assert_eq!(status.exception_code(), ExceptionCode::ILLEGAL_STATE);
        assert_eq!(status.service_specific_error(), 0);
        assert_eq!(status.get_description(), "Status(-5, EX_ILLEGAL_STATE): 'message'".to_string());
        for code in [ExceptionCode::NULL_POINTER, ExceptionCode::UNSUPPORTED_OPERATION,
            ExceptionCode::SECURITY, ExceptionCode::ILLEGAL_STATE] {
            let original = Status::new_exception_str(code, Some("message"));
            let copied = Status::from_ndk_fields(code as i32, StatusCode::OK as i32, 0,
                Some("message"), None);
            assert_eq!(copied, original);
        }
        // Reuse this original status test for local-reference ownership. The opaque byte is
        // a lifetime fixture, not a Throwable/class mapping or a simulated remote exception.
        use std::sync::Arc;
        unsafe extern "C" fn retain(raw: *mut std::ffi::c_void) {
            Arc::increment_strong_count(raw.cast::<u8>());
        }
        unsafe extern "C" fn release(raw: *mut std::ffi::c_void) {
            drop(Arc::from_raw(raw.cast::<u8>()));
        }
        let object = Arc::new(42u8);
        let thrown = unsafe { LocalException::from_owned(
            Arc::into_raw(object.clone()).cast_mut().cast(),
            std::ptr::null(), retain, release) };
        let status = status.with_local_exception(thrown);
        let copy = status.local_exception().unwrap().clone();
        assert_eq!(copy.object(), Arc::as_ptr(&object).cast_mut().cast());
        assert_eq!(Arc::strong_count(&object), 3);
        let fields_only = Status::from_ndk_fields(status.exception_code() as i32,
            status.transaction_error() as i32, 0, Some("message"), None);
        assert_eq!(fields_only, status);
        assert!(fields_only.local_exception().is_none()); // never infer identity from fields
        drop(status);
        assert_eq!(Arc::strong_count(&object), 2);
        let (raw, readout, _, release) = copy.into_raw_parts();
        assert!(readout.is_null());
        unsafe { release(raw); }
        assert_eq!(Arc::strong_count(&object), 1);
    }

    #[test]
    fn make_exception_null() {
        let status = Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some("one\0two"));

        assert!(!status.is_ok());
        assert_eq!(status.exception_code(), ExceptionCode::ILLEGAL_STATE);
        assert_eq!(status.service_specific_error(), 0);
        assert_eq!(status.get_description(), "Status(-5, EX_ILLEGAL_STATE): ''".to_string());
    }
}
