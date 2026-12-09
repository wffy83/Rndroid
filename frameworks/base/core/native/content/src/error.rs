// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Content failure carrier shared by Framework producers and SDK consumers.
//! Resolver/provider state stays in Framework; all borrowed C fields are copied locally,
//! and owned exception references retain their original producer operations and release.
use native_content_resolver_abi as abi;
use binder::Status;
use std::{fmt, sync::Arc};

/// Original Content operation failure, retaining its exact owner exception references.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContentError {
    /// Invalid Content URI reported by its original parser.
    InvalidUri(String),
    /// Invalid original caller attribution.
    InvalidAttribution,
    /// Invalid user routing request.
    InvalidUser(i32),
    /// The original authority lookup did not find a provider.
    ProviderNotFound {
        /// Requested authority.
        authority: String,
        /// Requested user.
        user_id: i32,
    },
    /// The resolved provider was not published before its original timeout.
    ProviderNotReady {
        /// Requested authority.
        authority: String,
        /// Requested user.
        user_id: i32,
    },
    /// The provider's original Binder connection died.
    ProviderDead,
    /// Original Framework dereference failure, distinct from a missing provider or transport.
    NullPointer(String),
    /// The original Content permission check rejected the operation.
    PermissionDenied(String),
    /// Original Native operation diagnostic without invented Throwable metadata.
    Operation(String),
    /// Same-process SQLite owner failure: its exact outer class and original cause lease.
    /// Producers must derive `class` from the same retained DatabaseError, never its text.
    Database {
        /// Exact class supplied by the original SQLite/transport producer.
        class: native_sqlite_error_class::DatabaseExceptionClass,
        /// The producer's original nullable `Throwable.getMessage`, never `toString`.
        message: Option<String>,
        /// Owned original database failure.
        original: native_handler_runtime::CallbackFailure,
    },
    /// The DatabaseUtils-classified provider Binder result. A local Status retains its
    /// original exception lease; a remote result has only DatabaseUtils' parcel class.
    DatabaseTransport {
        /// Exact class supplied by the original SQLite/transport producer.
        class: native_sqlite_error_class::DatabaseExceptionClass,
        /// Original Binder status and its LocalException lease.
        status: std::sync::Arc<binder::Status>,
    },
    /// Original unchecked owner callback, retained across same-process observer dispatch.
    Original(native_handler_runtime::CallbackFailure),
    /// An observer proxy's real checked RemoteException carrier, not a provider failure.
    RemoteObserver(std::sync::Arc<binder::Status>),
    /// Provider transport RemoteException retained for the caller's original catch boundary.
    RemoteProvider(std::sync::Arc<binder::Status>),
    /// notifyChange's actual Binder exception, including its code and original local lease.
    /// The notifying Settings owner must distinguish its SecurityException catch from other
    /// failures without parsing an error description or discarding the captured producer.
    NotificationStatus(std::sync::Arc<binder::Status>),
}

impl fmt::Display for ContentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUri(detail) => write!(formatter, "invalid content URI: {detail}"),
            Self::InvalidAttribution => formatter.write_str("invalid content attribution"),
            Self::InvalidUser(user_id) => write!(formatter, "invalid content user {user_id}"),
            Self::ProviderNotFound { authority, user_id } => {
                write!(
                    formatter,
                    "no content provider {authority:?} for user {user_id}"
                )
            }
            Self::ProviderNotReady { authority, user_id } => write!(
                formatter,
                "content provider {authority:?} for user {user_id} was not published before timeout"
            ),
            Self::ProviderDead => formatter.write_str("content provider Binder is dead"),
            Self::NullPointer(detail) => formatter.write_str(detail),
            Self::PermissionDenied(detail) => write!(formatter, "permission denied: {detail}"),
            Self::Operation(detail) => formatter.write_str(detail),
            Self::Database { original, .. } => fmt::Display::fmt(original, formatter),
            Self::DatabaseTransport { status, .. } => fmt::Display::fmt(status, formatter),
            Self::Original(failure) => fmt::Display::fmt(failure, formatter),
            Self::RemoteObserver(status) => fmt::Display::fmt(status, formatter),
            Self::RemoteProvider(status) => fmt::Display::fmt(status, formatter),
            Self::NotificationStatus(status) => fmt::Display::fmt(status, formatter),
        }
    }
}

impl ContentError {
    /// Exact original `catch (SQLiteException)` membership where a producer retained class.
    /// Opaque failures are not promoted from their diagnostic strings.
    pub fn is_sqlite_exception(&self) -> bool {
        match self {
            Self::Database { class, .. } | Self::DatabaseTransport { class, .. } =>
                class.is_sqlite_exception(),
            _ => false,
        }
    }

    /// Original `catch (Exception)` membership. `None` means the producer did not
    /// retain enough Throwable metadata; callers must propagate that failure.
    pub fn is_java_exception(&self) -> Option<bool> {
        match self {
            Self::Database { class, .. } | Self::DatabaseTransport { class, .. } =>
                class.is_java_exception(),
            Self::NullPointer(_) | Self::PermissionDenied(_)
            | Self::RemoteObserver(_) | Self::RemoteProvider(_) => Some(true),
            Self::NotificationStatus(status) => Self::status_is_java_exception(status),
            Self::Original(failure) => Self::original_is_java_exception(failure),
            Self::InvalidUri(_) | Self::InvalidAttribution | Self::InvalidUser(_)
            | Self::ProviderNotFound { .. } | Self::ProviderNotReady { .. }
            | Self::ProviderDead
            | Self::Operation(_) => None,
        }
    }

    fn original_is_java_exception(
        failure: &native_handler_runtime::CallbackFailure,
    ) -> Option<bool> {
        let original = failure.uncaught()?;
        let result = if original.readout.context.is_null() {
            None
        } else if original.readout.operations.java_error {
            Some(false)
        } else if original.readout.operations.runtime_exception {
            Some(true)
        } else {
            // A checked Exception and a direct Throwable are indistinguishable here.
            None
        };
        // `uncaught()` acquired an independent reference.  Do not leak that lease
        // merely to inspect the original producer-declared class flags.
        unsafe { original.error.destroy.expect("original exception lease release")(
            original.error.payload); }
        result
    }

    fn status_is_java_exception(status: &binder::Status) -> Option<bool> {
        if let Some(readout) = status.local_exception().and_then(|original| unsafe {
            original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
        }) {
            if readout.java_error { return Some(false); }
            if readout.runtime_exception { return Some(true); }
            // `!java_error && !runtime_exception` may be a checked Exception or a
            // bare Throwable, so it does not establish the outer catch category.
            return None;
        }
        match status.exception_code() {
            binder::ExceptionCode::SECURITY | binder::ExceptionCode::BAD_PARCELABLE
            | binder::ExceptionCode::ILLEGAL_ARGUMENT | binder::ExceptionCode::NULL_POINTER
            | binder::ExceptionCode::ILLEGAL_STATE | binder::ExceptionCode::NETWORK_MAIN_THREAD
            | binder::ExceptionCode::UNSUPPORTED_OPERATION
            | binder::ExceptionCode::SERVICE_SPECIFIC => Some(true),
            _ => None,
        }
    }

    /// A provider's checked transport failure, not an unchecked local callback exception.
    pub fn is_provider_remote_exception(&self) -> bool {
        matches!(self, Self::ProviderDead | Self::RemoteProvider(_))
    }
    /// Only DeadObjectException triggers ContentResolver's original unstable-provider retry.
    pub fn is_provider_dead(&self) -> bool {
        match self {
            Self::ProviderDead => true,
            Self::RemoteProvider(status) => status.is_dead_object(),
            _ => false,
        }
    }
    /// Original SettingsProvider's notification catch, using the actual exception category.
    /// Native opaque diagnostics do not acquire a guessed SecurityException classification.
    pub fn is_notification_security_exception(&self) -> bool {
        match self {
            Self::NotificationStatus(status) => status.exception_code() == binder::ExceptionCode::SECURITY,
            Self::PermissionDenied(_) => true,
            _ => false,
        }
    }

    /// Transfers this failure to the original callback/uncaught error boundary.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Database { original, .. } => original,
            Self::DatabaseTransport { status, .. } => native_binder_failure_sdk::status_to_callback_failure(
                retained_status(status)),
            Self::Original(failure) => failure,
            Self::NotificationStatus(status) | Self::RemoteProvider(status) => native_binder_failure_sdk::status_to_callback_failure(
                retained_status(status)),
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}
impl std::error::Error for ContentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Original(failure) => Some(failure),
            Self::Database { original, .. } => Some(original),
            Self::DatabaseTransport { status, .. } => Some(status.as_ref()),
            Self::RemoteObserver(status) => Some(status.as_ref()),
            Self::RemoteProvider(status) => Some(status.as_ref()),
            Self::NotificationStatus(status) => Some(status.as_ref()),
            _ => None,
        }
    }
}

/// Returns the original Status, cloning only its existing fields/LocalException lease
/// when another local owner still holds the same status.
pub fn retained_status(status: std::sync::Arc<Status>) -> Status {
    match std::sync::Arc::try_unwrap(status) {
        Ok(status) => status,
        Err(status) => {
            let copy = Status::from_ndk_fields(status.exception_code() as i32,
                status.raw_transaction_error(), status.service_specific_error(),
                Some(&status.exception_message()), status.transaction_request_size());
            match status.local_exception() {
                Some(original) => copy.with_local_exception(original.clone()),
                None => copy,
            }
        }
    }
}


/// Adopts the original failure/status references transferred by a synchronous C callback.
/// # Safety
/// `value` must point to one live Content resolver ABI error. Its borrowed fields remain
/// valid for this call, and each non-null failure/LocalException reference transfers once.
pub unsafe fn import_content_error(value: *const abi::Error) -> ContentError {
    let value = &*value;
    let detail = || text(value.detail).to_owned();
    match value.kind {
        abi::INVALID_URI => ContentError::InvalidUri(detail()),
        abi::INVALID_ATTRIBUTION => ContentError::InvalidAttribution,
        abi::INVALID_USER => ContentError::InvalidUser(value.user_id),
        abi::PROVIDER_NOT_FOUND => ContentError::ProviderNotFound { authority: detail(), user_id: value.user_id },
        abi::PROVIDER_NOT_READY => ContentError::ProviderNotReady { authority: detail(), user_id: value.user_id },
        abi::PROVIDER_DEAD => ContentError::ProviderDead,
        abi::NULL_POINTER => ContentError::NullPointer(detail()),
        abi::PERMISSION_DENIED => ContentError::PermissionDenied(detail()),
        abi::OPERATION => ContentError::Operation(detail()),
        abi::DATABASE => ContentError::Database {
            class: native_sqlite_error_class::DatabaseExceptionClass::from_abi(value.database_class),
            message: value.has_database_message.then(detail),
            original: native_handler_runtime::CallbackFailure::from_owned_handle(value.failure),
        },
        abi::ORIGINAL => ContentError::Original(
            native_handler_runtime::CallbackFailure::from_owned_handle(value.failure)),
        abi::REMOTE_OBSERVER | abi::NOTIFICATION_STATUS | abi::REMOTE_PROVIDER
        | abi::DATABASE_TRANSPORT => {
            let mut status = binder::Status::from_ndk_fields(value.exception, value.transaction,
                value.service_specific, Some(text(value.detail)), value.has_request_size.then_some(value.request_size));
            if !value.object.is_null() {
                status = status.with_local_exception(binder::LocalException::from_owned(value.object,
                    value.readout, value.retain.unwrap(), value.release.unwrap()));
            }
            if value.kind == abi::REMOTE_OBSERVER { ContentError::RemoteObserver(Arc::new(status)) }
            else if value.kind == abi::REMOTE_PROVIDER { ContentError::RemoteProvider(Arc::new(status)) }
            else if value.kind == abi::DATABASE_TRANSPORT { ContentError::DatabaseTransport {
                class: native_sqlite_error_class::DatabaseExceptionClass::from_abi(value.database_class),
                status: Arc::new(status),
            } }
            else { ContentError::NotificationStatus(Arc::new(status)) }
        }
        _ => unreachable!("ContentResolver C ABI error tag"),
    }
}

unsafe fn text<'a>(value: abi::Bytes) -> &'a str {
    let bytes = if value.len == 0 { &[] } else {
        std::slice::from_raw_parts(value.data, value.len)
    };
    std::str::from_utf8_unchecked(bytes)
}
