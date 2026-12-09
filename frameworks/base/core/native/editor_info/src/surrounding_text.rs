// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SurroundingText and EditorInfo's initial surrounding-text trimming.
use super::proxy;
use crate::native_parcel_owner::value::{ParcelableCreatorMatch, TypedParcelableCreator};
use crate::native_spannable::{PlainText, TextLease};
use crate::native_text_utils::parcel::{read_char_sequence, write_char_sequence};
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use std::sync::OnceLock;

const MAX_TEXT_LENGTH: usize = 2048;
const MAX_SELECTION_LENGTH: usize = 1024;

/// Text copied with its Parcelable spans and the selection relative to it.
pub struct SurroundingText {
    text: TextLease,
    selection_start: i32,
    selection_end: i32,
    offset: i32,
    identity_hash: OnceLock<i32>,
}

impl SurroundingText {
    pub(crate) const CLASS: &'static str = "android.view.inputmethod.SurroundingText";

    pub(crate) fn new(text: TextLease, selection_start: i32, selection_end: i32, offset: i32)
        -> Result<Self, CallbackFailure> {
        let mut parcel = crate::native_parcel_owner::parcel::Parcel::obtain()?;
        parcel.with_borrowed(|parcel| write_char_sequence(Some(&text.resident()), parcel, 0))?;
        parcel.set_data_position(0);
        let text = parcel.with_borrowed(|parcel| read_char_sequence(parcel))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted();
        Ok(Self::from_text(text, selection_start, selection_end, offset))
    }

    fn from_text(text: TextLease, selection_start: i32, selection_end: i32, offset: i32) -> Self {
        Self { text, selection_start, selection_end, offset, identity_hash: OnceLock::new() }
    }

    pub(crate) fn parts(&self) -> (&TextLease, [i32; 3]) {
        (&self.text, [self.selection_start, self.selection_end, self.offset])
    }

    pub(super) fn is_equal_to(&self, other: &Self) -> Result<bool, CallbackFailure> {
        if std::ptr::eq(self, other) { return Ok(true); }
        if self.parts().1 != other.parts().1 { return Ok(false); }
        crate::native_text_utils::equals(Some(&self.text.resident()), Some(&other.text.resident()))
    }

    pub(crate) const CREATOR: TypedParcelableCreator<Self> = TypedParcelableCreator {
        required_class: Self::CLASS,
        lookup: |name| if name.iter().copied().eq(Self::CLASS.encode_utf16()) {
            ParcelableCreatorMatch::Creator(Self::read_from_parcel)
        } else { ParcelableCreatorMatch::Unimplemented },
        object_to_string: |value| {
            let hash = *value.identity_hash.get_or_init(|| {
                extern "C" { fn arc4random() -> u32; }
                (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
            });
            native_object_sdk::default_to_string(Self::CLASS, hash)
        },
    };

    pub(super) fn for_editor(text: &[u16], offset: i32, selection_start: i32, selection_end: i32)
        -> Result<Option<Self>, CallbackFailure> {
        let start = selection_start.min(selection_end).wrapping_sub(offset);
        let end = selection_start.max(selection_end).wrapping_sub(offset);
        if offset < 0 || start < 0 || end < start || end as usize > text.len() {
            return Ok(None);
        }
        if text.len() <= MAX_TEXT_LENGTH {
            let text = PlainText::from_owned(text.to_vec()).rooted();
            return Ok(Some(Self::from_text(text, start, end, offset)));
        }
        Self::trim(text, offset, start as usize, end as usize).map(Some)
    }

    fn trim(text: &[u16], offset: i32, start: usize, end: usize) -> Result<Self, CallbackFailure> {
        let source_selection = end - start;
        let selection = if source_selection > MAX_SELECTION_LENGTH { 0 } else { source_selection };
        let remainder = MAX_TEXT_LENGTH - selection;
        let preferred_before = start.min((0.8 * remainder as f64) as usize);
        let mut after = (text.len() - end).min(remainder - preferred_before);
        let mut before = start.min(remainder - after);
        let mut head = start - before;

        if (0xdc00..=0xdfff).contains(&text[head]) {
            before = before.checked_sub(1).ok_or_else(invalid_text_range)?;
            head += 1;
        }
        let tail = end.checked_add(after).and_then(|end| end.checked_sub(1))
            .ok_or_else(invalid_text_range)?;
        if (0xd800..=0xdbff).contains(&text[tail]) {
            after = after.checked_sub(1).ok_or_else(invalid_text_range)?;
        }

        let value = if source_selection == selection {
            text[head..end + after].to_vec()
        } else {
            let mut value = Vec::with_capacity(before + after);
            value.extend_from_slice(&text[head..start]);
            value.extend_from_slice(&text[end..end + after]);
            value
        };
        let text = PlainText::from_owned(value).rooted();
        Ok(Self::from_text(text, before as i32, (before + selection) as i32, offset.wrapping_add(head as i32)))
    }

    pub(crate) fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_char_sequence(Some(&self.text.resident()), parcel, 0)?;
        for field in [self.selection_start, self.selection_end, self.offset] {
            proxy::write_int(parcel, field).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }

    pub(crate) fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let text = read_char_sequence(parcel)?.map_or_else(|| PlainText::from_owned(Vec::new()).rooted(), |text| text.rooted());
        let selection_start = proxy::read_int(parcel);
        let selection_end = proxy::read_int(parcel);
        let offset = proxy::read_int(parcel);
        Self::new(text, selection_start, selection_end, offset)
    }
}

fn invalid_text_range() -> CallbackFailure {
    native_throwable_sdk::string_index_out_of_bounds_message(None)
}
