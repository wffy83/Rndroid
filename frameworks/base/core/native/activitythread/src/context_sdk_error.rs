// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical pure Context operation errors and stable C completion/value adapters.
use binder::{binder_impl::{Deserialize, Parcel}, unstable_api::AsNative, ExceptionCode, Status, StatusCode};
use native_context_sdk_abi::{Complete, Reference, StatusRef};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Actual original operation failure, kept separate from SDK value-transport failures.
#[derive(Debug)]
pub enum Error {
    /// Original Status and its original C-layout LocalException lifetime/readout.
    Framework(Status),
    /// Non-Status owner failure with its original opaque CallbackFailure reference.
    Original(CallbackFailure),
    /// The original checked PackageManager.NameNotFoundException, not Resources.NotFound.
    NameNotFound(CallbackFailure),
    /// Actual Binder Parcel value-transport failure, not a nullable/default API result.
    Parcel(StatusCode),
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(value) => std::fmt::Display::fmt(value, out),
            Self::Original(value) | Self::NameNotFound(value) => std::fmt::Display::fmt(value, out),
            Self::Parcel(value) => write!(out, "Context SDK value transport failed: {value}"),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Framework(value) => Some(value),
            Self::Original(value) | Self::NameNotFound(value) => Some(value),
            Self::Parcel(_) => None }
    }
}
impl Error {
    /// Reads only the original createPackageContext checked failure branch.
    pub fn is_name_not_found(&self) -> bool { matches!(self, Self::NameNotFound(_)) }
    /// Reads only the real Status code; opaque Throwable diagnostics are never classified.
    pub fn exception_code(&self) -> Option<ExceptionCode> {
        match self { Self::Framework(status) => Some(status.exception_code()), _ => None }
    }
    /// Transfers the allocating owner's actual Throwable/Status lease without recapture.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Framework(status) => native_binder_failure_sdk::status_to_callback_failure(status),
            Self::Original(value) | Self::NameNotFound(value) => value,
            Self::Parcel(status) => native_binder_failure_sdk::status_to_callback_failure(status.into()),
        }
    }
    /// Retains the original exception readout when the existing consumer replies through Binder.
    pub fn into_status(self) -> Status {
        match self {
            Self::Framework(status) => status,
            Self::Original(value) | Self::NameNotFound(value) =>
                native_binder_failure_sdk::callback_failure_to_status(value),
            Self::Parcel(status) => status.into(),
        }
    }
}
/// Copies the borrowed original Status and adopts the producer-owned failure lease.
///
/// # Safety
/// The Status reference must remain valid until its result has been copied. A non-null
/// failure must be an owned CallbackFailure handle transferred by its producer once.
pub unsafe fn copied_error(status: StatusRef, failure: *mut c_void) -> Result<(), Error> {
    let failure = (!failure.is_null()).then(|| CallbackFailure::from_owned_handle(failure));
    status.copy_result().map_err(Error::Framework)?;
    failure.map_or(Ok(()), |failure| Err(Error::Original(failure)))
}
/// Receives a synchronous original object result through stable C reference carriers.
///
/// # Safety
/// Output must point to the caller's live `Option<Result<Option<Reference>, Error>>`
/// slot. Any non-null reference and Status must remain valid during this call; a
/// non-null failure transfers its producer-owned CallbackFailure lease exactly once.
// API: M:android.content.Context#getSystemService(Class<T>)
pub unsafe extern "C" fn receive_reference(output: *mut c_void, reference: *const Reference,
    status: StatusRef, failure: *mut c_void) {
    *output.cast::<Option<Result<Option<Reference>, Error>>>() =
        Some(copied_error(status, failure).map(|()| reference.as_ref().cloned()));
}
/// Receives a synchronous original completion without retaining the caller's output slot.
///
/// # Safety
/// Output must point to the caller's live `Option<Result<(), Error>>` slot. The
/// Status must remain valid during this call, and a non-null failure transfers its
/// producer-owned CallbackFailure lease exactly once.
// API: M:android.content.Context#checkPermission(String,int,int)
pub unsafe extern "C" fn receive_complete(output: *mut c_void, status: StatusRef, failure: *mut c_void) {
    *output.cast::<Option<Result<(), Error>>>() = Some(copied_error(status, failure));
}
/// Reads the original Parcel value after the operation's synchronous completion.
pub fn value_call<T: Deserialize>(call: impl FnOnce(*mut c_void, Complete, *mut c_void)) -> Result<T, Error> {
    parcel_call(call)?.read().map_err(Error::Parcel)
}
/// Runs one original value operation, keeping its Parcel and completion slot local.
/// The supplied operation completes synchronously before returning.
pub fn parcel_call(call: impl FnOnce(*mut c_void, Complete, *mut c_void)) -> Result<Parcel, Error> {
    let mut parcel = Parcel::new();
    let mut result = None;
    call(parcel.as_native_mut().cast(), receive_complete,
        (&mut result as *mut Option<Result<(), Error>>).cast());
    result.expect("synchronous Context SDK completion")?;
    unsafe { parcel.set_data_position(0).map_err(Error::Parcel)?; }
    Ok(parcel)
}
/// Runs one original void operation with a synchronous, stack-local completion slot.
pub fn void_call(call: impl FnOnce(Complete, *mut c_void)) -> Result<(), Error> {
    let mut result = None;
    call(receive_complete, (&mut result as *mut Option<Result<(), Error>>).cast());
    result.expect("synchronous Context SDK completion")
}
