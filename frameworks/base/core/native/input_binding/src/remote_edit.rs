// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IRemoteInputConnection editing transactions shared by its invoker and Stub.
use binder::binder_impl::{BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_binder_failure_sdk::{status_to_callback_failure, transact_with_descriptor};
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::KeyEvent;
use crate::native_spannable::TextRef;
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

/// Descriptor of the original IME-to-editor Binder.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IRemoteInputConnection";
/// Original deleteSurroundingText AIDL transaction.
pub const DELETE_SURROUNDING_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 4;
/// Original deleteSurroundingTextInCodePoints AIDL transaction.
pub const DELETE_SURROUNDING_TEXT_IN_CODE_POINTS: TransactionCode = FIRST_CALL_TRANSACTION + 5;
/// Original setComposingText AIDL transaction.
pub const SET_COMPOSING_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 6;
/// Original finishComposingText AIDL transaction.
pub const FINISH_COMPOSING_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 8;
/// Original commitText AIDL transaction.
pub const COMMIT_TEXT: TransactionCode = FIRST_CALL_TRANSACTION + 9;
/// Original setSelection AIDL transaction.
pub const SET_SELECTION: TransactionCode = FIRST_CALL_TRANSACTION + 13;
/// Original performEditorAction AIDL transaction.
pub const PERFORM_EDITOR_ACTION: TransactionCode = FIRST_CALL_TRANSACTION + 14;
/// Original setComposingRegion AIDL transaction.
pub const SET_COMPOSING_REGION: TransactionCode = FIRST_CALL_TRANSACTION + 24;
/// Original beginBatchEdit AIDL transaction.
pub const BEGIN_BATCH_EDIT: TransactionCode = FIRST_CALL_TRANSACTION + 16;
/// Original endBatchEdit AIDL transaction.
pub const END_BATCH_EDIT: TransactionCode = FIRST_CALL_TRANSACTION + 17;
/// Original sendKeyEvent AIDL transaction.
pub const SEND_KEY_EVENT: TransactionCode = FIRST_CALL_TRANSACTION + 18;

/// Editing arguments retained through the original connection's Looper handoff.
pub enum Edit {
    /// Original surrounding deletion arguments.
    DeleteSurrounding {
        /// Count before the selection.
        before: i32,
        /// Count after the selection.
        after: i32,
        /// Whether the method counts Unicode code points instead of UTF-16 units.
        code_points: bool,
    },
    /// Removes the composing spans without replacing any text.
    FinishComposing,
    /// Action from the original EditorInfo rather than a physical key.
    EditorAction(i32),
    /// Marks the start or end of one edit batch on the current connection.
    Batch {
        /// True for beginBatchEdit, false for endBatchEdit.
        begin: bool,
    },
    /// A KeyEvent sent to the editor, retaining the nullable typed Parcelable.
    SendKeyEvent(Option<Arc<KeyEvent>>),
    /// A committed or composing replacement and its relative cursor position.
    ReplaceText {
        /// Same decoded CharSequence, including the nullable wire value.
        text: Option<TextRef>,
        /// Cursor position relative to the replacement, as passed by the IME.
        cursor: i32,
        /// True for setComposingText, false for commitText.
        composing: bool,
    },
    /// Selection on the active editor.
    SetSelection {
        /// Original anchor offset.
        start: i32,
        /// Original extent offset.
        end: i32,
    },
    /// Selection of the composing spans on the original editor.
    ComposingRegion {
        /// First UTF-16 position as reported by the IME.
        start: i32,
        /// Last UTF-16 position as reported by the IME.
        end: i32,
    },
}

/// Original declared endpoint name used by Binder and the editor's tracing.
pub fn method_name(code: TransactionCode) -> Option<&'static str> {
    match code {
        DELETE_SURROUNDING_TEXT => Some("deleteSurroundingText"),
        DELETE_SURROUNDING_TEXT_IN_CODE_POINTS => Some("deleteSurroundingTextInCodePoints"),
        SET_COMPOSING_TEXT => Some("setComposingText"),
        FINISH_COMPOSING_TEXT => Some("finishComposingText"),
        COMMIT_TEXT => Some("commitText"),
        SET_SELECTION => Some("setSelection"),
        PERFORM_EDITOR_ACTION => Some("performEditorAction"),
        SET_COMPOSING_REGION => Some("setComposingRegion"),
        BEGIN_BATCH_EDIT => Some("beginBatchEdit"),
        END_BATCH_EDIT => Some("endBatchEdit"),
        SEND_KEY_EVENT => Some("sendKeyEvent"),
        _ => None,
    }
}

/// Reads the same nullable hand-written InputConnectionCommandHeader.
pub fn read_session(parcel: &BorrowedParcel<'_>) -> Result<Option<i32>, binder::StatusCode> {
    let present = parcel.read::<i32>()?;
    if present == 0 { Ok(None) } else { parcel.read::<i32>().map(Some) }
}

/// Reads the method arguments after the command header.
pub fn read_edit(code: TransactionCode, parcel: &BorrowedParcel<'_>)
    -> Result<Edit, CallbackFailure> {
    let read_int = || parcel.read::<i32>().map_err(|status| status_to_callback_failure(status.into()));
    match code {
        DELETE_SURROUNDING_TEXT | DELETE_SURROUNDING_TEXT_IN_CODE_POINTS => Ok(Edit::DeleteSurrounding {
            before: read_int()?, after: read_int()?, code_points: code == DELETE_SURROUNDING_TEXT_IN_CODE_POINTS,
        }),
        FINISH_COMPOSING_TEXT => Ok(Edit::FinishComposing),
        BEGIN_BATCH_EDIT | END_BATCH_EDIT => Ok(Edit::Batch { begin: code == BEGIN_BATCH_EDIT }),
        SEND_KEY_EVENT => {
            let event = if read_int()? == 0 {
                None
            } else {
                // The typed KeyEvent CREATOR skips the InputEvent discriminator.
                read_int()?;
                Some(KeyEvent::create_from_parcel_body(parcel)?)
            };
            Ok(Edit::SendKeyEvent(event))
        }
        COMMIT_TEXT | SET_COMPOSING_TEXT => Ok(Edit::ReplaceText {
            text: crate::native_text_utils::parcel::read_char_sequence(parcel)?, cursor: read_int()?,
            composing: code == SET_COMPOSING_TEXT,
        }),
        SET_SELECTION => Ok(Edit::SetSelection { start: read_int()?, end: read_int()? }),
        SET_COMPOSING_REGION => Ok(Edit::ComposingRegion { start: read_int()?, end: read_int()? }),
        PERFORM_EDITOR_ACTION => Ok(Edit::EditorAction(read_int()?)),
        _ => Err(status_to_callback_failure(binder::StatusCode::UNKNOWN_TRANSACTION.into())),
    }
}

impl Edit {
    /// Submits a one-way edit and reports transport acceptance as the original invoker does.
    pub fn send(&self, connection: &binder::SpIBinder, session: i32)
        -> Result<bool, CallbackFailure> {
        let code = match self {
            Self::DeleteSurrounding { code_points: true, .. } => DELETE_SURROUNDING_TEXT_IN_CODE_POINTS,
            Self::DeleteSurrounding { code_points: false, .. } => DELETE_SURROUNDING_TEXT,
            Self::FinishComposing => FINISH_COMPOSING_TEXT,
            Self::ReplaceText { composing: true, .. } => SET_COMPOSING_TEXT,
            Self::ReplaceText { composing: false, .. } => COMMIT_TEXT,
            Self::SetSelection { .. } => SET_SELECTION,
            Self::ComposingRegion { .. } => SET_COMPOSING_REGION,
            Self::EditorAction(_) => PERFORM_EDITOR_ACTION,
            Self::Batch { begin: true } => BEGIN_BATCH_EDIT,
            Self::Batch { begin: false } => END_BATCH_EDIT,
            Self::SendKeyEvent(_) => SEND_KEY_EVENT,
        };
        let descriptor = DESCRIPTOR.to_utf16_vec();
        match transact_with_descriptor(connection, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| {
            // InputConnectionCommandHeader is hand-written: marker then session ID.
            native_binder_death::proxy::write_int(&mut parcel, 1).map_err(status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut parcel, session).map_err(status_to_callback_failure)?;
            match self {
                Self::DeleteSurrounding { before, after, .. } => {
                    native_binder_death::proxy::write_int(&mut parcel, *before)
                        .map_err(status_to_callback_failure)?;
                    native_binder_death::proxy::write_int(&mut parcel, *after)
                        .map_err(status_to_callback_failure)
                }
                Self::FinishComposing | Self::Batch { .. } => Ok(()),
                Self::EditorAction(action) => native_binder_death::proxy::write_int(&mut parcel, *action)
                    .map_err(status_to_callback_failure),
                Self::SendKeyEvent(event) => {
                    native_binder_death::proxy::write_int(&mut parcel, i32::from(event.is_some()))
                        .map_err(status_to_callback_failure)?;
                    if let Some(event) = event {
                        event.write_to_parcel(&mut parcel)?;
                    }
                    Ok(())
                }
                Self::ReplaceText { text, cursor, .. } => {
                    crate::native_text_utils::parcel::write_char_sequence(text.as_ref(), &mut parcel, 0)?;
                    native_binder_death::proxy::write_int(&mut parcel, *cursor)
                        .map_err(status_to_callback_failure)
                }
                Self::SetSelection { start, end } | Self::ComposingRegion { start, end } => {
                    native_binder_death::proxy::write_int(&mut parcel, *start).map_err(status_to_callback_failure)?;
                    native_binder_death::proxy::write_int(&mut parcel, *end).map_err(status_to_callback_failure)
                }
            }
        }) {
            Ok(_) => Ok(true),
            Err(error) if error.remote_exception => Ok(false),
            Err(error) => Err(error.failure),
        }
    }
}
