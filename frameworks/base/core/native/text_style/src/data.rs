// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original inert editable-text span data. Constructing/parceling these values
//! does not initialize SpellChecker, suggestion services, popup UI or classifiers.
use crate::native_text_style::{CharacterStyle, ParcelableSpan};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::SpanObject;
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}};

/// Original SpellCheckSpan's one mutable data field, not a checking service.
pub struct SpellCheckSpan { in_progress: AtomicBool }
impl SpellCheckSpan {
    /// Original no-argument constructor initializes its real field to false.
    pub fn new() -> Arc<Self> { Arc::new(Self { in_progress: AtomicBool::new(false) }) }
    /// Original Parcel int != 0; no extra boolean range check.
    pub fn from_parcel(parcel: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { in_progress: AtomicBool::new(native_binder_death::proxy::read_int(
            crate::native_text_style::parcel::source(parcel)?) != 0) }))
    }
    /// Original setter, with no scheduling/IPC or replacement checker state.
    pub fn set_spell_check_in_progress(&self, value: bool) { self.in_progress.store(value, Ordering::Relaxed); }
    /// Original live field getter.
    pub fn is_spell_check_in_progress(&self) -> bool { self.in_progress.load(Ordering::Relaxed) }
    /// Original no-file-descriptor Parcelable contents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl ParcelableSpan for SpellCheckSpan {
    fn simple_class_name(&self) -> &str { "SpellCheckSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(20) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        crate::native_text_style::parcel::write_int(crate::native_text_style::parcel::destination(parcel)?, i32::from(self.is_spell_check_in_progress()))
    }
}
impl SpanObject for SpellCheckSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
}

/// Original SuggestionRangeSpan background data and actual draw-state update.
/// This class has NO UpdateAppearance marker in this tree's declaration.
pub struct SuggestionRangeSpan { background: AtomicU32 }
impl SuggestionRangeSpan {
    /// Original fully transparent-black field initialization.
    pub fn new() -> Arc<Self> { Arc::new(Self { background: AtomicU32::new(0) }) }
    /// Original Parcel one-int constructor.
    pub fn from_parcel(parcel: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { background: AtomicU32::new(native_binder_death::proxy::read_int(
            crate::native_text_style::parcel::source(parcel)?) as u32) }))
    }
    /// Original live color assignment.
    pub fn set_background_color(&self, color: u32) { self.background.store(color, Ordering::Relaxed); }
    /// Original live color getter.
    pub fn background_color(&self) -> u32 { self.background.load(Ordering::Relaxed) }
    /// Original Parcelable contents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl CharacterStyle for SuggestionRangeSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        paint.background_color = self.background_color(); Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
}
impl ParcelableSpan for SuggestionRangeSpan {
    fn simple_class_name(&self) -> &str { "SuggestionRangeSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(21) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        crate::native_text_style::parcel::write_int(crate::native_text_style::parcel::destination(parcel)?, self.background_color() as i32)
    }
}
impl SpanObject for SuggestionRangeSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
}
