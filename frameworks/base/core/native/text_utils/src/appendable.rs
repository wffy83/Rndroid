// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original non-Spanned mutable Appendable result; fields stay in Core's SAME
//! StringBuilder. This Text facet does not allocate another Android sequence.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_string_builder::{AppendError, Error, StringBuilder};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{CharacterArray, PlainText, Text, TextLease, TextRange};
use crate::native_text_style_interfaces::{StyleSpanned, StyleText};
use std::sync::Arc;

pub(super) struct BuilderText { value: Arc<StringBuilder> }
impl BuilderText {
    pub(super) fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { value: StringBuilder::new().map_err(carrier_failure)? }))
    }
    pub(super) fn append_char(&self, unit: u16) -> Result<(), CallbackFailure> {
        self.value.append_char(unit).map_err(carrier_failure)
    }
    pub(super) fn substring(&self, range: TextRange) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        self.value.substring([range.start, range.end]).map_err(carrier_failure)
    }
    pub(super) fn append_sequence(&self, source: &dyn Text, range: TextRange)
        -> Result<(), CallbackFailure> {
        self.value.append_sequence([range.start, range.end], || source.len(),
            |index| source.char_at(index)).map_err(|failure| match failure {
                AppendError::Carrier(failure) => carrier_failure(failure),
                AppendError::Callback(failure) => failure,
            })
    }
}
impl StyleText for BuilderText {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.value.len()) }
    fn char_at(&self, offset: i32) -> Result<u16, CallbackFailure> {
        self.value.char_at(offset).map_err(carrier_failure)
    }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { None }
}
impl Text for BuilderText {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn object_identity(&self) -> usize { Arc::as_ptr(&self.value) as usize }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.value.len()) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        self.value.char_at(index).map_err(carrier_failure)
    }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> {
        self.value.get_chars([range.start, range.end], destination, offset).map_err(carrier_failure)
    }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        // SAME destination, not a temporary followed by a second commit. This
        // concrete Core field operation invokes no virtual source callback.
        let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.value.get_chars([range.start, range.end], &mut destination, offset).map_err(carrier_failure)
    }
    fn bulk_chars(&self) -> bool { true }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let string = self.value.string_value().map_err(carrier_failure)?;
        let mut output = Vec::new();
        output.try_reserve_exact(string.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.extend_from_slice(&string);
        Ok(output)
    }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        self.value.string_value().map_err(carrier_failure)
    }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        Ok(PlainText::from_value(self.value.substring([range.start, range.end])
            .map_err(carrier_failure)?).rooted())
    }
}
pub(super) fn carrier_failure(error: Error) -> CallbackFailure {
    match error {
        Error::Allocation(None) => native_throwable_sdk::out_of_memory_failure(),
        Error::Allocation(Some(message)) => native_throwable_sdk::out_of_memory_message(Some(
            &message.to_utf16_vec())),
        Error::StringBounds(message) => native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &message.to_utf16_vec())),
        Error::Bounds(message) => native_throwable_sdk::index_out_of_bounds_message(Some(
            &message.to_utf16_vec())),
        Error::NegativeSize(length) => native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec())),
        Error::ArrayBounds { length, index } => native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={length}; index={index}").to_utf16_vec())),
    }
}
