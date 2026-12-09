// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Failures of the original calendar-common parser and its actual shared suppliers.
use native_handler_runtime::CallbackFailure;

/// Actual private parser catch categories; no VM class lookup or guessed Native classification.
#[derive(Debug)]
pub enum Error {
    /// An unchanged failure from a shared Android owner.
    Original(CallbackFailure),
    /// The original checked DateException with its original UTF-16 message.
    Date(Declared),
    /// EventRecurrence.InvalidFormatException, distinct from DateException.
    InvalidFormat(Declared),
}

/// A completed original private exception, not an assumed classification of a failed
/// constructor. The same Throwable/capture is used by logging, catches and propagation.
#[derive(Debug)]
pub struct Declared {
    message: Vec<u16>,
    original: CallbackFailure,
}

/// One result from the same calendar-common owner.
pub type Result<T> = std::result::Result<T, Error>;

impl From<CallbackFailure> for Error {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}

impl Error {
    /// Original DateException(String), retaining a constructor failure outside its catch.
    pub fn date(message: Vec<u16>) -> Self {
        match native_throwable_sdk::exception_message(Some(&message),
            Some("com.android.calendarcommon2.DateException")) {
            Ok(original) => Self::Date(Declared { message,
                original: original.into_callback_failure() }),
            Err(construction) => Self::Original(construction),
        }
    }
    /// Original InvalidFormatException(String), without reclassifying OOM/Error/unknown
    /// failures of its RuntimeException superclass construction as a parser exception.
    pub fn invalid_format(message: Vec<u16>) -> Self {
        match native_throwable_sdk::runtime_exception_declared(
            "com.android.calendarcommon2.EventRecurrence$InvalidFormatException", Some(&message)) {
            Ok(original) => Self::InvalidFormat(Declared { message,
                original: original.into_callback_failure() }),
            Err(construction) => Self::Original(construction),
        }
    }
    /// Same original Throwable/opaque supplier failure, borrowed through the enclosing Error.
    pub fn original(&self) -> &CallbackFailure {
        match self { Self::Original(original) => original,
            Self::Date(declared) | Self::InvalidFormat(declared) => &declared.original }
    }
    /// Original private checked catch, only after successful construction.
    pub fn is_date(&self) -> bool { matches!(self, Self::Date(_)) }
    /// Original private InvalidFormat catch, never inferred from a Native error string.
    pub fn is_invalid_format(&self) -> bool { matches!(self, Self::InvalidFormat(_)) }
    /// Original RuntimeException catch uses the producer's membership for supplier errors.
    pub fn is_runtime(&self) -> bool {
        native_throwable_sdk::borrowed_readout(self.original())
            .map_or(false, |readout| !readout.context.is_null() && readout.operations.runtime_exception)
    }
    /// Transfers the original failure without re-running its constructor or capture.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(original) => original,
            Self::Date(declared) | Self::InvalidFormat(declared) => declared.original }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(original) => original.fmt(output),
            Self::Date(declared) | Self::InvalidFormat(declared) =>
                output.write_str(&String::from_utf16_lossy(&declared.message)),
        }
    }
}

impl std::error::Error for Error {}
