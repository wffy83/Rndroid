// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ReplacementTransformationMethod, including its live Spanned wrapper.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TransformationFocus, TransformationMethod};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{CharacterArray, PlainText, Span, SpanKind, SpanObject,
    Spanned, SpannedString, Text, TextLease, TextRange, TextRef};
use crate::native_text_style_interfaces::{StyleSpanned, StyleText};
use crate::native_view::ViewObject;
use once_cell::sync::Lazy;
use std::{any::Any, sync::{Arc, Mutex}};

/// Actual original char[] carrier. Aliases share mutable, fixed-length elements.
/// This folds language storage only; it does not add a Java array runtime.
pub type ReplacementCharacters = CharacterArray;

/// Original protected virtual getters; null/throw are observed at the original
/// getter or later dereference, not rejected when a transformation is installed.
pub trait ReplacementTransformationMethod: Send + Sync {
    /// Original getOriginal is evaluated before getReplacement.
    fn original(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure>;
    /// Same original replacement array, including a legal unobserved null field.
    fn replacement(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure>;
    /// Same inherited ReplacementTransformationMethod.getTransformation body.
    fn transform(&self, source: Option<TextRef>) -> Result<Option<TextLease>, CallbackFailure> {
        transform(self, source)
    }
}

fn transform<T: ReplacementTransformationMethod + ?Sized>(method: &T, source: Option<TextRef>)
    -> Result<Option<TextLease>, CallbackFailure> {
    transform_body(method, source)
}
fn transform_body<T: ReplacementTransformationMethod + ?Sized>(method: &T, source: Option<TextRef>)
    -> Result<Option<TextLease>, CallbackFailure> {
    let original = method.original()?;
    let replacement = method.replacement()?;
    let editable = source.as_ref().map_or(false, |source| source.text().editable().is_some());
    if !editable {
        let original = original.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = array_len(original);
        let mut do_nothing = true;
        for index in 0..count {
            let needle = array_at(original, index)?;
            if crate::native_spannable::text_utils::index_of(source.as_ref().map(TextRef::text), needle)? >= 0 {
                do_nothing = false;
                break;
            }
        }
        if do_nothing { return Ok(source.as_ref().map(|source| source.rooted())); }
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if source.text().spannable().is_none() {
            let transformed = ReplacementText { source: source.clone(), original: Some(original.clone()), replacement };
            return if source.text().spanned().is_some() {
                SpannedString::new_rooted(&transformed, false).map(Some)
            } else {
                Ok(Some(PlainText::from_value(transformed.string_value()?).rooted()))
            };
        }
    }
    let result = TextRef::new(Arc::new(ReplacementText {
        source: source.ok_or_else(native_throwable_sdk::null_pointer_failure)?, original, replacement,
    }));
    Ok(Some(result.rooted()))
}

struct ReplacementText {
    source: TextRef,
    original: Option<ReplacementCharacters>,
    replacement: Option<ReplacementCharacters>,
}
impl ReplacementText {
    fn spanned_source(&self) -> &dyn Spanned {
        self.source.text().spanned().expect("original SpannedReplacementCharSequence source")
    }
    fn copied_string(&self, range: TextRange) -> Result<TextRef, CallbackFailure> {
        let length = range.end.wrapping_sub(range.start);
        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec()))); }
        let mut chars = new_chars(length as usize)?;
        self.get_chars(range, &mut chars, 0)?;
        Ok(PlainText::from_owned(chars))
    }
}
impl Text for ReplacementText {
    fn as_any(&self) -> &dyn Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn len(&self) -> Result<i32, CallbackFailure> { self.source.text().len() }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        let mut value = self.source.text().char_at(index)?;
        let original = self.original.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = array_len(original);
        for index in 0..count {
            // Unlike getChars, charAt compares the updated character each time:
            // mappings may therefore chain. Do not combine the two algorithms.
            if value == array_at(original, index)? {
                value = array_at(self.replacement.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?, index)?;
            }
        }
        Ok(value)
    }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> {
        self.source.text().get_chars(range, destination, offset)?;
        let end = range.end.wrapping_sub(range.start).wrapping_add(offset);
        let original = self.original.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = array_len(original);
        for at in offset..end {
            let value = *destination.get(at as usize).ok_or_else(array_failure)?;
            for index in 0..count {
                if value == array_at(original, index)? {
                    // Each comparison uses the OLD copied character; duplicate
                    // mappings overwrite, but they do not chain as charAt does.
                    destination[at as usize] = array_at(self.replacement.as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?, index)?;
                }
            }
        }
        Ok(())
    }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        self.source.text().get_chars_into(range, destination, offset)?;
        let end = range.end.wrapping_sub(range.start).wrapping_add(offset);
        let original = self.original.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = array_len(original);
        for at in offset..end {
            // Read the OLD destination character once. Each array read/store
            // has its own short borrow, so all three original arrays can alias.
            let value = {
                let destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                destination.get(at as usize).copied()
            }.ok_or_else(array_failure)?;
            for index in 0..count {
                if value == array_at(original, index)? {
                    let replacement = array_at(self.replacement.as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?, index)?;
                    destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[at as usize] = replacement;
                }
            }
        }
        Ok(())
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        // The Java body calls length for allocation, then length again for
        // getChars. An intervening source mutation must retain that distinction.
        let length = Text::len(self)?;
        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec()))); }
        let mut chars = new_chars(length as usize)?;
        self.get_chars(TextRange { start: 0, end: Text::len(self)? }, &mut chars, 0)?;
        Ok(chars)
    }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        if self.source.text().spanned().is_some() {
            // Original constructs the complete SpannedString FIRST, even when
            // only a small/invalid subsequence is requested.
            let whole = SpannedString::new_rooted(self, false)?;
            whole.text().sub_sequence(range)
        } else { Ok(self.copied_string(range)?.rooted()) }
    }
    fn spanned(&self) -> Option<&dyn Spanned> {
        self.source.text().spanned().map(|_| self as &dyn Spanned)
    }
    fn bulk_chars(&self) -> bool { true }
}
impl Spanned for ReplacementText {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, insertion_order: bool)
        -> Result<Vec<Span>, CallbackFailure> {
        self.spanned_source().get_spans(range, kind, insertion_order)
    }
    fn span_start(&self, what: &Span) -> Result<i32, CallbackFailure> { self.spanned_source().span_start(what) }
    fn span_end(&self, what: &Span) -> Result<i32, CallbackFailure> { self.spanned_source().span_end(what) }
    fn span_flags(&self, what: &Span) -> Result<i32, CallbackFailure> { self.spanned_source().span_flags(what) }
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>)
        -> Result<i32, CallbackFailure> { self.spanned_source().next_span_transition(start, limit, kind) }
}
impl StyleText for ReplacementText {
    fn len(&self) -> Result<i32, CallbackFailure> { Text::len(self) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { Text::char_at(self, index) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> {
        self.source.text().spanned().map(|_| self as &dyn StyleSpanned)
    }
}
impl StyleSpanned for ReplacementText {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.source.text().as_style_text().style_spans()
            .expect("original Spanned style projection").span_start_by_identity(identity)
    }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.source.text().as_style_text().style_spans()
            .expect("original Spanned style projection").span_end_by_identity(identity)
    }
}
fn array_len(array: &ReplacementCharacters) -> usize {
    array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
}
fn array_at(array: &ReplacementCharacters, index: usize) -> Result<u16, CallbackFailure> {
    // Drop each array guard before any subsequent array borrow. Original and
    // replacement can alias; a nested guard would invent a self-deadlock.
    let result = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).copied();
    result.ok_or_else(array_failure)
}
fn array_failure() -> CallbackFailure { native_throwable_sdk::array_index_out_of_bounds_message(None) }
fn new_chars(length: usize) -> Result<Vec<u16>, CallbackFailure> {
    let mut chars = Vec::new();
    chars.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    chars.resize(length, 0);
    Ok(chars)
}
fn characters(values: &[u16]) -> ReplacementCharacters { Arc::new(Mutex::new(values.into())) }

static SINGLE_ORIGINAL: Lazy<ReplacementCharacters> = Lazy::new(|| characters(&[10, 13]));
static SINGLE_REPLACEMENT: Lazy<ReplacementCharacters> = Lazy::new(|| characters(&[32, 0xfeff]));
static HIDE_ORIGINAL: Lazy<ReplacementCharacters> = Lazy::new(|| characters(&[13]));
static HIDE_REPLACEMENT: Lazy<ReplacementCharacters> = Lazy::new(|| characters(&[0xfeff]));
static SINGLE_INSTANCE: Lazy<Arc<SingleLineTransformationMethod>> = Lazy::new(SingleLineTransformationMethod::new);
static HIDE_INSTANCE: Lazy<Arc<HideReturnsTransformationMethod>> = Lazy::new(HideReturnsTransformationMethod::new);

/// Original SingleLineTransformationMethod class allocation.
pub struct SingleLineTransformationMethod { _allocation: u8 }
impl SingleLineTransformationMethod {
    /// Public constructor creates a distinct original class allocation.
    pub fn new() -> Arc<Self> { Arc::new(Self { _allocation: 0 }) }
    /// Original process-class singleton reference.
    pub fn get_instance() -> Arc<Self> { SINGLE_INSTANCE.clone() }
}
impl ReplacementTransformationMethod for SingleLineTransformationMethod {
    fn original(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure> { Ok(Some(SINGLE_ORIGINAL.clone())) }
    fn replacement(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure> { Ok(Some(SINGLE_REPLACEMENT.clone())) }
}
impl TransformationMethod for SingleLineTransformationMethod {
    fn get_transformation(&self, source: Option<TextRef>, _view: Option<&dyn ViewObject>)
        -> Result<Option<TextLease>, CallbackFailure> { ReplacementTransformationMethod::transform(self, source) }
    fn on_focus_changed(&self, _arguments: TransformationFocus<'_>) -> Result<(), CallbackFailure> { Ok(()) }
}
impl SpanObject for SingleLineTransformationMethod { fn as_any(&self) -> &dyn Any { self } }

/// Original HideReturnsTransformationMethod class allocation.
pub struct HideReturnsTransformationMethod { _allocation: u8 }
impl HideReturnsTransformationMethod {
    /// Public constructor creates a distinct original class allocation.
    pub fn new() -> Arc<Self> { Arc::new(Self { _allocation: 0 }) }
    /// Original process-class singleton reference.
    pub fn get_instance() -> Arc<Self> { HIDE_INSTANCE.clone() }
}
impl ReplacementTransformationMethod for HideReturnsTransformationMethod {
    fn original(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure> { Ok(Some(HIDE_ORIGINAL.clone())) }
    fn replacement(&self) -> Result<Option<ReplacementCharacters>, CallbackFailure> { Ok(Some(HIDE_REPLACEMENT.clone())) }
}
impl TransformationMethod for HideReturnsTransformationMethod {
    fn get_transformation(&self, source: Option<TextRef>, _view: Option<&dyn ViewObject>)
        -> Result<Option<TextLease>, CallbackFailure> { ReplacementTransformationMethod::transform(self, source) }
    fn on_focus_changed(&self, _arguments: TransformationFocus<'_>) -> Result<(), CallbackFailure> { Ok(()) }
}
impl SpanObject for HideReturnsTransformationMethod { fn as_any(&self) -> &dyn Any { self } }
