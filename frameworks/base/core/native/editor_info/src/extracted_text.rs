// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The input-method ExtractedText and ExtractedTextRequest Parcelable fields.

use crate::native_spannable::TextLease;
use crate::native_text_utils::parcel::{read_char_sequence, write_char_sequence};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::sync::OnceLock;

/// Input method's original request, including the advisory size hints.
#[derive(Clone, Copy)]
pub struct ExtractedTextRequest {
    pub(crate) token: i32,
    pub(crate) flags: i32,
    pub(crate) hint_max_lines: i32,
    pub(crate) hint_max_chars: i32,
}

impl ExtractedTextRequest {
    pub(crate) fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        for value in [self.token, self.flags, self.hint_max_lines, self.hint_max_chars] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }

    pub(crate) fn read(parcel: &BorrowedParcel<'_>) -> Self {
        Self {
            token: proxy::read_int(parcel),
            flags: proxy::read_int(parcel),
            hint_max_lines: proxy::read_int(parcel),
            hint_max_chars: proxy::read_int(parcel),
        }
    }
}

/// One full or partial extract of the original editor, including its nullable hint.
pub struct ExtractedText {
    pub(crate) text: Option<TextLease>,
    pub(crate) start_offset: i32,
    pub(crate) partial_start_offset: i32,
    pub(crate) partial_end_offset: i32,
    pub(crate) selection_start: i32,
    pub(crate) selection_end: i32,
    pub(crate) flags: i32,
    pub(crate) hint: Option<TextLease>,
    pub(crate) identity_hash: OnceLock<i32>,
}

impl ExtractedText {
    pub(crate) const CLASS: &'static str = "android.view.inputmethod.ExtractedText";

    pub(crate) fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_char_sequence(self.text.as_ref().map(TextLease::resident).as_ref(), parcel, 0)?;
        for value in [self.start_offset, self.partial_start_offset, self.partial_end_offset,
            self.selection_start, self.selection_end, self.flags] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        write_char_sequence(self.hint.as_ref().map(TextLease::resident).as_ref(), parcel, 0)
    }

    pub(crate) fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            text: read_char_sequence(parcel)?.map(|text| text.rooted()),
            start_offset: proxy::read_int(parcel),
            partial_start_offset: proxy::read_int(parcel),
            partial_end_offset: proxy::read_int(parcel),
            selection_start: proxy::read_int(parcel),
            selection_end: proxy::read_int(parcel),
            flags: proxy::read_int(parcel),
            hint: read_char_sequence(parcel)?.map(|text| text.rooted()),
            identity_hash: OnceLock::new(),
        })
    }

    pub(crate) fn default_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = *self.identity_hash.get_or_init(|| {
            extern "C" { fn arc4random() -> u32; }
            (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
        });
        native_object_sdk::default_to_string(Self::CLASS, hash)
    }
}
