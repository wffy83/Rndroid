// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ClickableSpan instance fields and URLSpan's String/Parcel state.
//! The bounded URL leaf preserves a real Clickable class facet. Its original
//! ActivityStarter execution is not yet paired; invoking it fails explicitly.
use crate::native_text_style::{CharacterStyle, ClickableSpan, ParcelableSpan};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::SpanObject;
use crate::native_text_paint::TextPaint;
use std::sync::{atomic::{AtomicI32, Ordering}, Arc};

static ID_COUNTER: AtomicI32 = AtomicI32::new(0);

/// Actual ClickableSpan superclass instance state, shared by all its leaves.
/// It contains no click dispatcher, View, URL registry or extra Android object.
pub struct ClickableState { id: i32 }
impl ClickableState {
    /// Original sIdCounter++ evaluation, including wrapping int arithmetic.
    /// Separate relaxed load/store keep the original unsynchronized read/write
    /// nature (rather than inventing an atomic uniqueness/ordering contract).
    pub fn new() -> Self {
        let id = ID_COUNTER.load(Ordering::Relaxed);
        ID_COUNTER.store(id.wrapping_add(1), Ordering::Relaxed);
        Self { id }
    }
    /// Original getId on this actual ClickableSpan allocation.
    pub fn id(&self) -> i32 { self.id }
    /// Original inherited updateDrawState: color first, underline flag second.
    pub fn update_draw_state(&self, paint: &mut TextPaint) {
        paint.paint.set_color(paint.link_color);
        let flags = unsafe { crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle()) };
        unsafe { crate::native_graphics_paint::set_flags(paint.paint.as_native_handle(), flags | 8) };
    }
}
impl Default for ClickableState { fn default() -> Self { Self::new() } }

/// Actual original URLSpan, retaining its nullable immutable String allocation.
pub struct URLSpan { clickable: ClickableState, url: Option<Arc<Vec<u16>>> }
impl URLSpan {
    /// Original constructor is assignment-only: a null URL is legal here.
    pub fn new(url: Option<Arc<Vec<u16>>>) -> Arc<Self> {
        Arc::new(Self { clickable: ClickableState::new(), url })
    }
    /// Original superclass initialization precedes the Parcel dereference and
    /// readString. A failing read still consumes that original Clickable ID.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let clickable = ClickableState::new();
        let source = crate::native_text_style::parcel::source(source)?;
        let url = crate::native_text_style::parcel::read_string(source)?.map(Arc::new);
        Ok(Arc::new(Self { clickable, url }))
    }
    /// Same original String, not a parsed/reformatted URL or copied content.
    pub fn url(&self) -> Option<Arc<Vec<u16>>> { self.url.clone() }
    /// Original inherited getId.
    pub fn id(&self) -> i32 { self.clickable.id() }
    /// Original Parcelable describes no special file-descriptor contents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl CharacterStyle for URLSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.clickable.update_draw_state(paint); Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
}
impl ClickableSpan for URLSpan {
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
    fn id(&self) -> Result<i32, CallbackFailure> { Ok(self.clickable.id()) }
    fn on_click(&self, _widget: Option<&native_application_abi::Reference>)
        -> Result<(), CallbackFailure> {
        // Deliberately not an ActivityNotFoundException, null-widget check or
        // successful dispatch. The original URI/Intent/Context/startActivity
        // path and its narrow ANFE catch remain an explicit unfinished branch.
        Err(CallbackFailure::new(UnpairedUrlClick))
    }
}
#[derive(Debug)]
struct UnpairedUrlClick;
impl std::fmt::Display for UnpairedUrlClick {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("URLSpan.onClick requires the original ActivityStarter execution path")
    }
}
impl std::error::Error for UnpairedUrlClick {}
impl ParcelableSpan for URLSpan {
    fn simple_class_name(&self) -> &str { "URLSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(11) }
    fn write_to_parcel_internal(&self, destination: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let destination = crate::native_text_style::parcel::destination(destination)?;
        crate::native_text_style::parcel::write_string(destination, self.url.as_ref().map(|value| value.as_slice()))
    }
}
impl SpanObject for URLSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn clickable_span(&self) -> Option<&dyn ClickableSpan> { Some(self) }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
    fn update_appearance(&self) -> bool { true }
}
