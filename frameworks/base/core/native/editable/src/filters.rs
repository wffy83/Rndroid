// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputFilter data/dispatch contract. AllCaps uses the shared ICU
//! CaseMap/Edits supplier; no second uppercase or span-remapping algorithm.
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{InputFilter, PlainText, Spanned, Text, TextRange, TextLease};

/// Original LengthFilter, including its unvalidated maximum field.
pub struct LengthFilter { maximum: i32 }
impl LengthFilter {
    /// Original constructor stores max without an annotation-derived guard.
    pub fn new(maximum: i32) -> Self { Self { maximum } }
    /// Original getMax.
    pub fn maximum(&self) -> i32 { self.maximum }
}
impl InputFilter for LengthFilter {
    fn length_filter_maximum(&self)->Option<i32>{Some(self.maximum)}
    fn filter(&self, source: &dyn Text, range: TextRange, destination: &dyn Spanned,
        destination_range: TextRange) -> Result<Option<TextLease>, CallbackFailure> {
        let keep = self.maximum.wrapping_sub(destination.len()?.wrapping_sub(
            destination_range.end.wrapping_sub(destination_range.start)));
        if keep <= 0 { return Ok(Some(PlainText::from_owned(Vec::new()).rooted())); }
        if keep >= range.end.wrapping_sub(range.start) { return Ok(None); }
        let mut keep = keep.wrapping_add(range.start);
        if (0xd800..=0xdbff).contains(&source.char_at(keep.wrapping_sub(1))?) {
            keep = keep.wrapping_sub(1);
            if keep == range.start { return Ok(Some(PlainText::from_owned(Vec::new()).rooted())); }
        }
        source.sub_sequence(TextRange { start: range.start, end: keep }).map(Some)
    }
}
