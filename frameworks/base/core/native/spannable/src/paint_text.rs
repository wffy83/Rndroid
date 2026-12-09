// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same actual android.text object borrowed by Paint's CharSequence overloads.
use super::{PlainText, SpannedString, SpannableString, Text, TextRange};
use crate::native_graphics_paint::{PaintGraphicsCursor, PaintStringKind, PaintText};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Synchronous original text projection, not a new CharSequence allocation,
/// snapshot or owner. The caller keeps the actual Text/lease alive throughout.
pub struct PaintTextBorrow<'a>(&'a dyn Text);
impl<'a> PaintTextBorrow<'a> {
    /// Borrows exactly this source; class facts/getChars remain on it.
    pub fn new(text: &'a dyn Text) -> Self { Self(text) }
}
impl PaintText for PaintTextBorrow<'_> {
    fn string_kind(&self) -> PaintStringKind {
        let source = self.0.as_any();
        if source.is::<PlainText>() { PaintStringKind::String }
        else if source.is::<SpannedString>() { PaintStringKind::SpannedString }
        else if source.is::<SpannableString>() { PaintStringKind::SpannableString }
        else { PaintStringKind::Other }
    }
    fn len(&self) -> Result<i32, CallbackFailure> { self.0.len() }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> { self.0.string_value() }
    fn get_chars_into(&self, range: [i32; 2],
        destination: &crate::native_graphics_temporary_buffer::CharacterArray) -> Result<(), CallbackFailure> {
        self.0.get_chars_into(TextRange { start: range[0], end: range[1] }, destination, 0)
    }
    fn graphics_cursor(&self) -> Option<&dyn PaintGraphicsCursor> {
        self.0.graphics_operations().map(|operations| operations.paint_cursor())
    }
}
