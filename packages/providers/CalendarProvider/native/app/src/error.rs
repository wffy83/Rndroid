// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original callback/SQLite catch facts used by CalendarProvider, without text classification.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{DatabaseError, DatabaseExceptionClass};
use native_database_cursor_client::CursorError;

pub(crate) type Result<T> = std::result::Result<T, Error>;
pub(crate) struct Error {
    original: CallbackFailure,
    class: DatabaseExceptionClass,
    remote_exception: bool,
    java_exception: bool,
    calendar_date: bool,
}
impl Error {
    pub(crate) fn is_runtime_exception(&self) -> bool {
        if self.class != DatabaseExceptionClass::Unknown { return true; }
        native_throwable_sdk::borrowed_readout(&self.original)
            .map_or(false, |readout| readout.operations.runtime_exception)
    }
    pub(crate) fn is_sql_exception(&self) -> bool { self.class.is_sqlite_exception() }
    pub(crate) fn is_calendar_date(&self) -> bool { self.calendar_date }
    pub(crate) fn original(&self) -> &CallbackFailure { &self.original }
    pub(crate) fn into_callback_failure(self) -> CallbackFailure { self.original }
    pub(crate) fn into_provider_failure(self) -> native_database_cursor_client::Failure {
        native_database_cursor_client::Failure { original: self.original.into_owned_handle(),
            class: self.class as i32, remote_exception: self.remote_exception,
            java_exception: self.java_exception }
    }
}
impl From<CallbackFailure> for Error {
    fn from(original: CallbackFailure) -> Self {
        let java_exception = native_throwable_sdk::is_exception(&original);
        Self { original, class: DatabaseExceptionClass::Unknown,
            remote_exception: false, java_exception, calendar_date: false }
    }
}
impl From<DatabaseError> for Error {
    fn from(error: DatabaseError) -> Self {
        let class = error.exception_class();
        let java_exception = error.is_java_exception() == Some(true);
        Self { original: error.into_callback_failure(), class,
            remote_exception: false, java_exception, calendar_date: false }
    }
}
impl From<CursorError> for Error {
    fn from(error: CursorError) -> Self {
        let failure = error.into_failure();
        Self { class: DatabaseExceptionClass::from_abi(failure.class),
            remote_exception: failure.remote_exception, java_exception: failure.java_exception,
            calendar_date: false,
            // SAFETY: CursorError transfers its one original CallbackFailure retention.
            original: unsafe { CallbackFailure::from_owned_handle(failure.original) } }
    }
}
impl From<native_calendar_common::error::Error> for Error {
    fn from(error: native_calendar_common::error::Error) -> Self {
        let calendar_date = error.is_date();
        let mut error = Self::from(error.into_callback_failure());
        error.calendar_date = calendar_date;
        error
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.original, output)
    }
}
impl std::fmt::Debug for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("CalendarProviderError").field("original", &self.original)
            .field("class", &self.class).finish()
    }
}
impl std::error::Error for Error {}

/// Java's explicit finally, not try-with-resources: cleanup failure replaces an in-flight error.
pub(crate) fn finally<T>(result: Result<T>, cleanup: impl FnOnce() -> Result<()>) -> Result<T> {
    cleanup()?;
    result
}
pub(crate) fn text(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
