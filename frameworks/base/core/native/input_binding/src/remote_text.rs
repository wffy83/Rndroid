// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IRemoteInputConnection queries whose replies travel through AndroidFuture.

use binder::binder_impl::{BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_handler_runtime::CallbackFailure;
use crate::native_editor_info::extracted_text::{ExtractedText, ExtractedTextRequest};
use crate::native_editor_info::surrounding_text::SurroundingText;
use crate::native_input_method_interface::android_future::{FutureValue, PendingFuture};
use crate::native_spannable::TextLease;
use native_binder_failure_sdk::{status_to_callback_failure, transact_with_descriptor};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

pub(crate) const TEXT_BEFORE_CURSOR: TransactionCode = FIRST_CALL_TRANSACTION;
pub(crate) const TEXT_AFTER_CURSOR: TransactionCode = FIRST_CALL_TRANSACTION + 1;
pub(crate) const CURSOR_CAPS_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 2;
pub(crate) const EXTRACTED_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 3;
pub(crate) const SELECTED_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 26;
pub(crate) const SURROUNDING_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 31;

/// Cursor query for the active editor session.
#[derive(Clone, Copy)]
pub enum Query {
    /// Reads up to the selection's first position.
    Before {
        /// Requested UTF-16 length.
        length: i32,
        /// Original GetTextType flags.
        flags: i32,
    },
    /// Reads from the selection's last position.
    After {
        /// Requested UTF-16 length.
        length: i32,
        /// Original GetTextType flags.
        flags: i32,
    },
    /// Reads the selected range, when it exists.
    Selected {
        /// Original GetTextType flags.
        flags: i32,
    },
    /// Queries capitalization at the cursor.
    CapsMode {
        /// The requested capitalization modes.
        modes: i32,
    },
    /// Requests the selected editor's extracted text and optional change monitoring.
    Extracted {
        /// Original nullable ExtractedTextRequest.
        request: Option<ExtractedTextRequest>,
        /// Original InputConnection.GET_EXTRACTED_TEXT_MONITOR mask.
        flags: i32,
    },
    /// Reads the selected range and text around it.
    Surrounding {
        /// Requested UTF-16 count before the first selection position.
        before: i32,
        /// Requested UTF-16 count after the last selection position.
        after: i32,
        /// Original GetTextType flags.
        flags: i32,
    },
}

/// Result returned by the editor, including a nullable CharSequence.
pub enum Reply {
    /// Original plain or styled text.
    Text(Option<TextLease>),
    /// Appropriate subset of requested capitalization modes.
    CapsMode(i32),
    /// Original nullable text with the relative selection and source offset.
    Surrounding(Option<Arc<SurroundingText>>),
    /// The original nullable extracted editor state.
    Extracted(Option<Arc<ExtractedText>>),
}

impl Query {
    pub(crate) fn invalid_length(self) -> Option<i32> {
        match self {
            Self::Before { length, .. } | Self::After { length, .. } if length < 0 => Some(length),
            Self::Surrounding { before, after, .. } if before < 0 || after < 0 => Some(before.min(after)),
            _ => None,
        }
    }

    pub(crate) fn unavailable(self) -> Reply {
        match self {
            Self::CapsMode { .. } => Reply::CapsMode(0),
            Self::Surrounding { .. } => Reply::Surrounding(None),
            Self::Extracted { .. } => Reply::Extracted(None),
            _ => Reply::Text(None),
        }
    }

    fn code(self) -> TransactionCode {
        match self {
            Self::Before { .. } => TEXT_BEFORE_CURSOR,
            Self::After { .. } => TEXT_AFTER_CURSOR,
            Self::Selected { .. } => SELECTED_TEXT,
            Self::CapsMode { .. } => CURSOR_CAPS_MODE,
            Self::Extracted { .. } => EXTRACTED_TEXT,
            Self::Surrounding { .. } => SURROUNDING_TEXT,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        method_name(self.code()).expect("declared IRemoteInputConnection query")
    }

    pub(crate) fn send(self, connection: &binder::SpIBinder, session: i32, future: &PendingFuture)
        -> Result<bool, CallbackFailure> {
        let descriptor = super::remote_edit::DESCRIPTOR.to_utf16_vec();
        match transact_with_descriptor(connection, &descriptor, self.code(), FLAG_ONEWAY, false, |mut data| {
            let mut write = |value| native_binder_death::proxy::write_int(&mut data, value).map_err(status_to_callback_failure);
            write(1)?; // InputConnectionCommandHeader presence
            write(session)?;
            match self {
                Self::Before { length, flags } | Self::After { length, flags } => {
                    write(length)?;
                    write(flags)?;
                }
                Self::Selected { flags } => write(flags)?,
                Self::CapsMode { modes } => write(modes)?,
                Self::Extracted { request, flags } => {
                    write(i32::from(request.is_some()))?;
                    if let Some(request) = request { request.write(&mut data)?; }
                    native_binder_death::proxy::write_int(&mut data, flags).map_err(status_to_callback_failure)?;
                }
                Self::Surrounding { before, after, flags } => {
                    write(before)?;
                    write(after)?;
                    write(flags)?;
                }
            }
            future.write_to_parcel(&mut data)
        }) {
            Ok(_) => Ok(true),
            Err(error) if error.remote_exception => Ok(false),
            Err(error) => Err(error.failure),
        }
    }

    pub(crate) fn reply(self, value: FutureValue) -> Result<Reply, CallbackFailure> {
        match (self, value) {
            (Self::CapsMode { .. }, FutureValue::Integer(value)) => Ok(Reply::CapsMode(value)),
            (Self::CapsMode { .. }, FutureValue::Null) => Ok(Reply::CapsMode(0)),
            (Self::CapsMode { .. }, _) => Err(status_to_callback_failure(binder::StatusCode::BAD_VALUE.into())),
            (Self::Surrounding { .. }, FutureValue::Surrounding(value)) => Ok(Reply::Surrounding(Some(value))),
            (Self::Surrounding { .. }, FutureValue::Null) => Ok(Reply::Surrounding(None)),
            (Self::Surrounding { .. }, _) => Err(status_to_callback_failure(binder::StatusCode::BAD_VALUE.into())),
            (Self::Extracted { .. }, FutureValue::Extracted(value)) => Ok(Reply::Extracted(Some(value))),
            (Self::Extracted { .. }, FutureValue::Null) => Ok(Reply::Extracted(None)),
            (Self::Extracted { .. }, _) => Err(status_to_callback_failure(binder::StatusCode::BAD_VALUE.into())),
            (_, FutureValue::Null) => Ok(Reply::Text(None)),
            (_, FutureValue::Text(value)) => Ok(Reply::Text(Some(value))),
            _ => Err(status_to_callback_failure(binder::StatusCode::BAD_VALUE.into())),
        }
    }
}

impl Reply {
    pub(crate) fn into_future(self) -> FutureValue {
        match self {
            Self::CapsMode(value) => FutureValue::Integer(value),
            Self::Text(value) => value.map_or(FutureValue::Null, FutureValue::Text),
            Self::Surrounding(value) => value.map_or(FutureValue::Null, FutureValue::Surrounding),
            Self::Extracted(value) => value.map_or(FutureValue::Null, FutureValue::Extracted),
        }
    }
}

pub(crate) fn method_name(code: TransactionCode) -> Option<&'static str> {
    match code {
        TEXT_BEFORE_CURSOR => Some("getTextBeforeCursor"),
        TEXT_AFTER_CURSOR => Some("getTextAfterCursor"),
        SELECTED_TEXT => Some("getSelectedText"),
        CURSOR_CAPS_MODE => Some("getCursorCapsMode"),
        EXTRACTED_TEXT => Some("getExtractedText"),
        SURROUNDING_TEXT => Some("getSurroundingText"),
        _ => None,
    }
}

pub(crate) fn read_query(code: TransactionCode, parcel: &BorrowedParcel<'_>)
    -> Result<Query, CallbackFailure> {
    use native_binder_failure_sdk::status_to_callback_failure as failure;
    let integer = || parcel.read::<i32>().map_err(|error| failure(error.into()));
    match code {
        TEXT_BEFORE_CURSOR => Ok(Query::Before { length: integer()?, flags: integer()? }),
        TEXT_AFTER_CURSOR => Ok(Query::After { length: integer()?, flags: integer()? }),
        SELECTED_TEXT => Ok(Query::Selected { flags: integer()? }),
        CURSOR_CAPS_MODE => Ok(Query::CapsMode { modes: integer()? }),
        EXTRACTED_TEXT => Ok(Query::Extracted {
            request: (integer()? != 0).then(|| ExtractedTextRequest::read(parcel)), flags: integer()?,
        }),
        SURROUNDING_TEXT => Ok(Query::Surrounding { before: integer()?, after: integer()?, flags: integer()? }),
        _ => Err(failure(binder::StatusCode::UNKNOWN_TRANSACTION.into())),
    }
}
