// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Layout.Ellipsizer/SpannedEllipsizer. The resident return edge to
//! Layout is weak; an outward reference retains the SAME whole Layout while
//! exposing the actual Ellipsizer identity and the source's buffer roots.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Layout;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{CharacterArray, PlainText, Span, SpanKind,
    Spanned, SpannableString, Text, TextLease, TextRange, TextRef, TruncateAt};
use crate::native_text_style_interfaces::{StyleSpanned, StyleText};
use std::{any::Any, sync::{Arc, Mutex, Weak}};

struct Fields { layout: Option<Weak<dyn Layout>>, _width: i32, method: Option<TruncateAt> }
/// One actual original Ellipsizer allocation; source is retained, not flattened.
pub(super) struct Ellipsizer {
    source: Option<TextRef>, spanned: bool, fields: Mutex<Fields>,
}
impl Ellipsizer {
    pub(super) fn new(source: Option<TextRef>) -> Arc<Self> {
        let spanned = source.as_ref().map_or(false, |source| source.text().spanned().is_some());
        Arc::new(Self { source, spanned, fields: Mutex::new(Fields {
            layout: None, _width: 0, method: None }) })
    }
    pub(super) fn attach(&self, layout: Weak<dyn Layout>, width: i32, method: Option<TruncateAt>) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.layout = Some(layout); fields._width = width; fields.method = method;
    }
    pub(super) fn reference(self: &Arc<Self>) -> TextRef {
        let layout = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout.as_ref().and_then(Weak::upgrade).expect("live Layout owns its Ellipsizer");
        // This is an external same-object reference, not another text owner or
        // Ellipsizer state. It is never installed in the resident Layout field.
        TextRef::new(Arc::new(EllipsizerReference { original: self.clone(), layout }))
    }
}
struct EllipsizerReference { original: Arc<Ellipsizer>, layout: Arc<dyn Layout> }
impl EllipsizerReference {
    fn source(&self) -> Result<&dyn Text, CallbackFailure> {
        self.original.source.as_ref().map(TextRef::text)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn source_spans(&self) -> Result<&dyn Spanned, CallbackFailure> {
        self.source()?.spanned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn lines(&self, range: TextRange) -> Result<[i32; 2], CallbackFailure> {
        Ok([self.layout.line_for_offset(range.start)?, self.layout.line_for_offset(range.end)?])
    }
    fn replace(&self, range: TextRange, line: i32, offset: i32,
        store: &mut dyn FnMut(i32, u16) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let count = self.layout.ellipsis_count(line)?;
        if count == 0 { return Ok(()); }
        let start = self.layout.ellipsis_start(line)?;
        let line_start = self.layout.line_start(line)?;
        let method = self.original.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).method;
        let value = crate::native_text_utils::ellipsis_string(method);
        let use_string = count >= value.len() as i32;
        let min = 0.max(range.start.wrapping_sub(start).wrapping_sub(line_start));
        let max = count.min(range.end.wrapping_sub(start).wrapping_sub(line_start));
        for index in min..max {
            let unit = if use_string && index < value.len() as i32 { value[index as usize] } else { 0xfeff };
            let at = offset.wrapping_add(index.wrapping_add(start).wrapping_add(line_start))
                .wrapping_sub(range.start);
            store(at, unit)?;
        }
        Ok(())
    }
    fn array(&self, range: TextRange) -> Result<CharacterArray, CallbackFailure> {
        let count = range.end.wrapping_sub(range.start);
        if count < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &count.to_string().to_utf16_vec()))); }
        let mut values = Vec::new();
        values.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(count as usize, 0);
        Ok(Arc::new(Mutex::new(values.into_boxed_slice())))
    }
}
impl Text for EllipsizerReference {
    fn as_any(&self) -> &dyn Any { self.original.as_ref() }
    fn object_identity(&self) -> usize { Arc::as_ptr(&self.original) as usize }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn len(&self) -> Result<i32, CallbackFailure> { self.source()?.len() }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        let buffer = crate::native_spannable::text_utils::obtain(1)?;
        self.get_chars_into(TextRange { start: index, end: index.wrapping_add(1) }, &buffer, 0)?;
        let value = buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[0];
        crate::native_spannable::text_utils::recycle(buffer);
        Ok(value)
    }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> {
        let lines = self.lines(range)?;
        self.source()?.get_chars(range, destination, offset)?;
        for line in lines[0]..=lines[1] {
            self.replace(range, line, offset, &mut |at, value| {
                let length = destination.len();
                *destination.get_mut(at as usize).ok_or_else(|| array_error(length, at))? = value; Ok(())
            })?;
        }
        Ok(())
    }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        let lines = self.lines(range)?;
        self.source()?.get_chars_into(range, destination, offset)?;
        for line in lines[0]..=lines[1] {
            self.replace(range, line, offset, &mut |at, value| {
                let failed = {
                    let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    match destination.get_mut(at as usize) {
                        Some(element) => { *element = value; None }, None => Some(destination.len()),
                    }
                };
                match failed { None => Ok(()), Some(length) => Err(array_error(length, at)) }
            })?;
        }
        Ok(())
    }
    fn bulk_chars(&self) -> bool { true }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let count = Text::len(self)?;
        let values = self.array(TextRange { start: 0, end: count })?;
        // Original toString reads length again after allocating the array.
        self.get_chars_into(TextRange { start: 0, end: Text::len(self)? }, &values, 0)?;
        let values = values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut output = Vec::new();
        output.try_reserve_exact(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.extend_from_slice(&values);
        Ok(output)
    }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        let values = self.array(range)?;
        self.get_chars_into(range, &values, 0)?;
        let string = {
            let values = values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut string = Vec::new();
            string.try_reserve_exact(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            string.extend_from_slice(&values);
            PlainText::from_owned(string)
        };
        if !self.original.spanned { return Ok(string.rooted()); }
        let (output, source) = SpannableString::new_with_source(string.text(), false)?;
        crate::native_text_utils::copy_spans_from(self.source_spans()?, range, Some(SpanKind::All),
            output.as_ref(), 0)?;
        Ok(source)
    }
    fn spanned(&self) -> Option<&dyn Spanned> { if self.original.spanned { Some(self) } else { None } }
}
impl Spanned for EllipsizerReference {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, ordered: bool)
        -> Result<Vec<Span>, CallbackFailure> { self.source_spans()?.get_spans(range, kind, ordered) }
    fn span_start(&self, span: &Span) -> Result<i32, CallbackFailure> { self.source_spans()?.span_start(span) }
    fn span_end(&self, span: &Span) -> Result<i32, CallbackFailure> { self.source_spans()?.span_end(span) }
    fn span_flags(&self, span: &Span) -> Result<i32, CallbackFailure> { self.source_spans()?.span_flags(span) }
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>)
        -> Result<i32, CallbackFailure> { self.source_spans()?.next_span_transition(start, limit, kind) }
}
impl StyleText for EllipsizerReference {
    fn len(&self) -> Result<i32, CallbackFailure> { Text::len(self) }
    fn char_at(&self, offset: i32) -> Result<u16, CallbackFailure> { Text::char_at(self, offset) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { if self.original.spanned { Some(self) } else { None } }
}
impl StyleSpanned for EllipsizerReference {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.source()?.as_style_text().style_spans().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .span_start_by_identity(identity)
    }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.source()?.as_style_text().style_spans().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .span_end_by_identity(identity)
    }
}
fn array_error(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec()))
}
