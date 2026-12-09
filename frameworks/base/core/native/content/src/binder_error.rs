// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Native Content error transport, retaining the existing carrier codes.
//! Known Framework permission/null failures remain distinct; full Throwable transport is pending.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_process_uid;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::ContentError;
use binder::{Status, StatusCode};
use native_sqlite_error_class::DatabaseExceptionClass;
const ERROR_INVALID_URI: i32 = 1;
const ERROR_INVALID_ATTRIBUTION: i32 = 2;
const ERROR_INVALID_USER: i32 = 3;
const ERROR_PROVIDER_NOT_FOUND: i32 = 4;
const ERROR_PROVIDER_NOT_READY: i32 = 5;
const ERROR_PROVIDER_DEAD: i32 = 6;
const ERROR_PERMISSION_DENIED: i32 = 7;
const ERROR_OPERATION: i32 = 8;
// Private NativeContent AIDL namespace. The middle byte is DatabaseUtils' original
// Parcel category; the low byte is the exact class for a same-process local lease.
// Remote readers deliberately reconstruct only the middle-byte Parcel class.
const ERROR_DATABASE_BASE: i32 = 0x5351_0000;

fn database_status(class: DatabaseExceptionClass,
    message: Option<String>,
    original: native_handler_runtime::CallbackFailure) -> Status {
    let Some(parcel_code) = class.database_utils_parcel_code() else {
        // An opaque SQLite-owner producer has no original DatabaseUtils class.
        // Retain its cause, but never substitute Throwable.toString for getMessage.
        return native_binder_death::failure::callback_failure_with_status(original,
            Status::new_service_specific_error_str(ERROR_OPERATION, message.as_deref()));
    };
    let code = ERROR_DATABASE_BASE | (parcel_code << 8) | class as i32;
    native_binder_death::failure::callback_failure_with_status(original,
        Status::new_service_specific_error_str(code, message.as_deref()))
}

fn database_class(status: &Status) -> Option<DatabaseExceptionClass> {
    if status.exception_code() != binder::ExceptionCode::SERVICE_SPECIFIC { return None; }
    let code = status.service_specific_error();
    if code & !0xffff != ERROR_DATABASE_BASE { return None; }
    let parcel_code = (code >> 8) & 0xff;
    let coarse = DatabaseExceptionClass::from_database_utils_parcel_code(parcel_code)?;
    let exact = DatabaseExceptionClass::try_from_abi(code & 0xff)?;
    if exact.database_utils_parcel_code() != Some(parcel_code) { return None; }
    // ContentStatus' local lease keeps the original class; a Parcel crossing has only
    // DatabaseUtils.readExceptionFromParcel's deliberately coarser class.
    Some(if status.local_exception().is_some() { exact } else { coarse })
}

// Temporary log-first diagnosis: no Status/Throwable/URI/Bundle payload printing.
// Missing decoder routing is UNKNOWN, not evidence of a null request authority.
#[track_caller]
pub fn diagnostic_status(operation: &'static str, authority: Option<(&str, i32)>, status: &Status) {
    #[cfg(target_os = "android")]
    {
        let site = std::panic::Location::caller();
        let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeContentDiag",
            &format!("DIAG binder-result op={operation} process_uid={} decoder_route={authority:?} exception={:?} service={} transport={:?} local_lease={} source={}:{}",
                native_process_uid::my_uid(), status.exception_code(), status.service_specific_error(),
                status.transaction_error(), status.local_exception().is_some(), site.file(), site.line()));
    }
    #[cfg(not(target_os = "android"))]
    let _ = (operation, authority, status);
}

#[track_caller]
pub fn content_status(error: ContentError) -> Status {
    #[cfg(target_os = "android")]
    {
        // Only the actual carrier is inspected; no producer/Throwable formatting.
        let kind = match &error {
            ContentError::InvalidUri(_) => "InvalidUri",
            ContentError::InvalidAttribution => "InvalidAttribution",
            ContentError::InvalidUser(_) => "InvalidUser",
            ContentError::ProviderNotFound { .. } => "ProviderNotFound",
            ContentError::ProviderNotReady { .. } => "ProviderNotReady",
            ContentError::ProviderDead => "ProviderDead",
            ContentError::PermissionDenied(_) => "PermissionDenied",
            ContentError::Operation(_) => "Operation",
            ContentError::Database { .. } => "Database",
            ContentError::DatabaseTransport { .. } => "DatabaseTransport",
            ContentError::NullPointer(_) => "NullPointer",
            ContentError::Original(_) => "Original_owner_failure_class_UNKNOWN",
            ContentError::RemoteObserver(_) => "RemoteObserver",
            ContentError::RemoteProvider(_) => "RemoteProvider",
            ContentError::NotificationStatus(_) => "NotificationStatus",
        };
        let site = std::panic::Location::caller();
        let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeContentDiag",
            &format!("DIAG error-encode kind={kind} source={}:{} payload=REDACTED", site.file(), site.line()));
    }
    let status = content_status_inner(error);
    diagnostic_status("ContentError.encode", None, &status);
    status
}

fn content_status_inner(error: ContentError) -> Status {
    if let ContentError::DatabaseTransport { status, .. } = error {
        return retained_status(status);
    }
    if let ContentError::Database { class, message, original } = error {
        return database_status(class, message, original);
    }
    if let ContentError::RemoteObserver(status) | ContentError::NotificationStatus(status)
        | ContentError::RemoteProvider(status) = error {
        return retained_status(status);
    }
    if let ContentError::Original(failure) = error {
        return original_status(failure);
    }
    if let ContentError::NullPointer(detail) = &error {
        return Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(detail));
    }
    // Native-only diagnostics have no Throwable producer. They stay in their existing
    // diagnostic namespace instead of acquiring a false remote SecurityException category.
    #[cfg(not(target_os = "android"))]
    if let ContentError::PermissionDenied(detail) = &error {
        return Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(detail));
    }
    let code = match error {
        ContentError::InvalidUri(_) => ERROR_INVALID_URI,
        ContentError::InvalidAttribution => ERROR_INVALID_ATTRIBUTION,
        ContentError::InvalidUser(_) => ERROR_INVALID_USER,
        ContentError::ProviderNotFound { .. } => ERROR_PROVIDER_NOT_FOUND,
        ContentError::ProviderNotReady { .. } => ERROR_PROVIDER_NOT_READY,
        ContentError::ProviderDead => ERROR_PROVIDER_DEAD,
        ContentError::PermissionDenied(_) => ERROR_PERMISSION_DENIED,
        ContentError::Operation(_) => ERROR_OPERATION,
        ContentError::Database { .. } | ContentError::DatabaseTransport { .. } =>
            unreachable!("handled SQLite owner error"),
        ContentError::NullPointer(_) => unreachable!("handled Framework exception"),
        ContentError::Original(_) => unreachable!("handled original owner failure"),
        ContentError::RemoteObserver(_) => unreachable!("handled observer RemoteException"),
        ContentError::RemoteProvider(_) => unreachable!("handled provider RemoteException"),
        ContentError::NotificationStatus(_) => unreachable!("handled notification exception"),
    };
    Status::new_service_specific_error_str(code, Some(error.to_string()))
}

pub(in crate::native_content_runtime) use native_content_error::retained_status;

/// ContentResolver's designated-user notifyChange catches only a real RemoteException and
/// rethrows it from SystemServer; all other Binder exception codes/local leases stay intact.
pub fn notification_error(status: Status) -> ContentError {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else {
        status
    };
    ContentError::NotificationStatus(std::sync::Arc::new(status))
}

/// ObserverCollector catches only its proxy's actual RemoteException. Unchecked local errors
/// retain their producer, and unclassified Status errors stay opaque rather than becoming text.
pub fn observer_error(status: Status) -> ContentError {
    if native_binder_death::is_remote_aidl_exception_status(&status) {
        return ContentError::RemoteObserver(std::sync::Arc::new(status));
    }
    ContentError::Original(native_binder_death::failure::status_to_callback_failure(status))
}

#[track_caller]
pub fn content_error(status: Status, authority: Option<(&str, i32)>) -> ContentError {
    diagnostic_status("ContentError.decode", authority, &status);
    // Retain the actual checked exception, including DeadObjectException. Resolver retry
    // predicates inspect its original category without discarding the printable Throwable.
    if native_binder_death::is_remote_aidl_exception_status(&status) {
        return ContentError::RemoteProvider(std::sync::Arc::new(status));
    }
    if let Some(class) = database_class(&status) {
        return ContentError::DatabaseTransport { class, status: std::sync::Arc::new(status) };
    }
    // Local Binder returns retain the producer's Throwable, independent of scalar Parcel codes.
    if status.local_exception().is_some() {
        return ContentError::Original(native_binder_death::failure::status_to_callback_failure(status));
    }
    if status.exception_code() == binder::ExceptionCode::NULL_POINTER {
        return ContentError::NullPointer(status.exception_message());
    }
    #[cfg(target_os = "android")]
    if matches!(status.exception_code(), binder::ExceptionCode::SECURITY
        | binder::ExceptionCode::ILLEGAL_ARGUMENT) {
        // Only a received concrete Parcel exception reaches here: a retained local object
        // already returned above. Construct its real class at the original decoder point.
        let message = status.exception_message().to_utf16_vec();
        let original = if status.exception_code() == binder::ExceptionCode::SECURITY {
            native_throwable_sdk::security_message(Some(&message))
        } else { native_throwable_sdk::illegal_argument_message(Some(&message)) };
        return ContentError::Original(original);
    }
    #[cfg(not(target_os = "android"))]
    if status.exception_code() == binder::ExceptionCode::SECURITY {
        return ContentError::PermissionDenied(status.exception_message());
    }
    if status.transaction_error() == StatusCode::DEAD_OBJECT {
        return ContentError::ProviderDead;
    }
    let detail = format!("Native Content Binder transaction failed: {status:?}");
    match status.service_specific_error() {
        ERROR_INVALID_URI => ContentError::InvalidUri(detail),
        ERROR_INVALID_ATTRIBUTION => ContentError::InvalidAttribution,
        ERROR_INVALID_USER => ContentError::InvalidUser(authority.map_or(-1, |(_, user)| user)),
        ERROR_PROVIDER_NOT_FOUND => {
            let (authority, user_id) = authority.unwrap_or(("<unknown>", -1));
            ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            }
        }
        ERROR_PROVIDER_NOT_READY => {
            let (authority, user_id) = authority.unwrap_or(("<unknown>", -1));
            ContentError::ProviderNotReady {
                authority: authority.to_owned(),
                user_id,
            }
        }
        ERROR_PROVIDER_DEAD => ContentError::ProviderDead,
        ERROR_PERMISSION_DENIED => ContentError::PermissionDenied(detail),
        _ => ContentError::Operation(detail),
    }
}

fn original_status(failure: native_handler_runtime::CallbackFailure) -> Status {
    #[cfg(target_os = "android")]
    if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
        if let Some(root) = unsafe { readout.root() } {
            if let Some(description) = unsafe { root.description.as_ref() } {
                let code = match description.catch_membership() {
                    Some(native_throwable_sdk::CatchMembership::Security) => Some(binder::ExceptionCode::SECURITY),
                    Some(native_throwable_sdk::CatchMembership::IllegalArgument |
                        native_throwable_sdk::CatchMembership::NumberFormat) => Some(binder::ExceptionCode::ILLEGAL_ARGUMENT),
                    _ => None,
                };
                if let Some(code) = code {
                    // Parcel's scalar AStatus carrier is UTF-8. Do not turn a legal String16
                    // message into lossy text or substitute Throwable.toString/getClass.
                    let message = match description.message().map(String::from_utf16).transpose() {
                        Ok(message) => message,
                        Err(_) => return native_binder_death::failure::callback_failure_with_status(failure,
                            Status::new_service_specific_error_str(ERROR_OPERATION, None::<String>)),
                    };
                    return native_binder_death::failure::callback_failure_with_status(failure,
                        Status::new_exception_str(code, message));
                }
            }
        }
    }
    native_binder_death::failure::callback_failure_with_status(failure,
        Status::new_service_specific_error_str(ERROR_OPERATION, None::<String>))
}
