// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DynamicDrawableSpan state and explicit superclass size/draw.
//! The concrete APP span keeps its own Drawable/tint fields. This original
//! Frame parent holds only vertical alignment and its original weak cache.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
use crate::native_graphics_drawable as native_drawable;
use native_application_abi::Reference;
use crate::native_dynamic_drawable_span_abi::Operations;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_paint::{FontMetricsIntReference, font_metrics_sdk};
use crate::native_graphics_paint::Paint;
use crate::native_spannable::{Span, SpanObject};
use crate::native_text_style_interfaces::{CharacterStyle, MetricAffectingSpan, ReplacementSpan, StyleText};
use std::{any::Any, ffi::c_void, mem::MaybeUninit, sync::{Arc, Mutex, Weak}};
type Drawable = native_drawable::sdk::DrawableReference;
// A strong local Drawable, as in the original getCachedDrawable caller. A miss
// additionally keeps the actual owned getDrawable API/source until after use.
// Retire the original loan before that independent API guard.
struct DrawableLoan { original: Drawable, api: Option<Reference> }
impl DrawableLoan {
}
struct DynamicDrawableSpan { operations: Operations, alignment: i32, cache: Mutex<Option<Weak<Mutex<DrawableInstanceHandle>>>>, same: Weak<Self> }
impl DynamicDrawableSpan {
    fn callback_receiver(&self) -> Result<Reference, CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(|| unpaired("same declaring DynamicDrawableSpan required"))?;
        Ok(crate::native_spannable::sdk::span_reference(Span::new(same).rooted()?))
    }
    unsafe fn cached_drawable(&self) -> Result<Option<DrawableLoan>, CallbackFailure> {
        let prior = self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(value) = prior.and_then(|value| value.upgrade()) {
            return Ok(Some(DrawableLoan { original: value, api: None }));
        }
        let mut present = false; let mut output = MaybeUninit::uninit();
        check((self.operations.get_drawable)(self.operations.instance.as_ptr(), &mut present, output.as_mut_ptr()))?;
        let api = if present { Some(output.assume_init()) } else { None };
        let drawable = api.as_ref().map(|source| native_drawable::sdk::acquire(source)).transpose()?;
        *self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = drawable.as_ref().map(Arc::downgrade);
        Ok(drawable.map(|original| DrawableLoan { original, api }))
    }
    unsafe fn super_size(&self, metrics: Option<&FontMetricsIntReference>) -> Result<i32, CallbackFailure> {
        let drawable = self.cached_drawable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = drawable.original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
        let rect = native_drawable::borrow_instance(handle).bounds()?;
        if let Some(metrics) = metrics { metrics.with_fields(|fields| {
            fields.ascent = rect.bottom.wrapping_neg(); fields.descent = 0;
            fields.top = fields.ascent; fields.bottom = 0;
        }); }
        Ok(rect.right)
    }
    unsafe fn super_draw(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        paint: *mut c_void, x: f32, vertical: [i32; 3]) -> Result<(), CallbackFailure> {
        let drawable = self.cached_drawable()?;
        // Original getCachedDrawable may return null: save still happens
        // before the first getBounds dereference (and no failure restore).
        canvas.save();
        let drawable = drawable.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = drawable.original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
        let rect = native_drawable::borrow_instance(handle).bounds()?;
        let mut y = vertical[2].wrapping_sub(rect.bottom);
        if self.alignment == 1 { y = y.wrapping_sub(crate::native_graphics_paint::font_metrics_int(paint, None).descent); }
        else if self.alignment == 2 { y = vertical[0].wrapping_add(vertical[2].wrapping_sub(vertical[0]) / 2)
        .wrapping_sub(rect.bottom.wrapping_sub(rect.top) / 2); }
        canvas.translate(x, y as f32);
        native_drawable::borrow_instance(handle).draw(canvas)?;
        canvas.restore()
    }
}
impl SpanObject for DynamicDrawableSpan {
    fn as_any(&self) -> &dyn Any { self }
    fn object_identity(&self) -> usize { self.operations.instance.as_ptr() as usize }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn metric_affecting_span(&self) -> Option<&dyn MetricAffectingSpan> { Some(self) }
    fn replacement_span(&self) -> Option<&dyn ReplacementSpan> { Some(self) }
    fn update_appearance(&self) -> bool { true }
    fn update_layout(&self) -> bool { true }
}
impl CharacterStyle for DynamicDrawableSpan {
    fn update_draw_state(&self, _: &mut crate::native_text_paint::TextPaint) -> Result<(), CallbackFailure> { Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
}
impl MetricAffectingSpan for DynamicDrawableSpan {
    fn update_measure_state(&self, _: &mut crate::native_text_paint::TextPaint) -> Result<(), CallbackFailure> { Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}
impl ReplacementSpan for DynamicDrawableSpan {
    fn as_metric_affecting_span(&self) -> &dyn MetricAffectingSpan { self }
    fn size(&self, paint: &mut Paint, _: Option<&dyn StyleText>, _: [i32; 2], metrics: Option<&FontMetricsIntReference>) -> Result<i32, CallbackFailure> {
        let receiver = self.callback_receiver()?;
        let metrics = metrics.cloned().map(font_metrics_sdk::reference);
        let mut result = 0;
        unsafe { check((self.operations.size)(self.operations.instance.as_ptr(), &receiver, paint.as_native_handle(),
            metrics.as_ref().map_or(std::ptr::null(), |value| value), &mut result)) }?;
        Ok(result)
    }
    unsafe fn draw(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>, _: Option<&dyn StyleText>, _: [i32; 2],
        x: f32, vertical: [i32; 3], paint: &mut Paint) -> Result<(), CallbackFailure> {
        let receiver = self.callback_receiver()?;
        let canvas = canvas.api_view()?;
        check((self.operations.draw)(self.operations.instance.as_ptr(), &receiver, &canvas, paint.as_native_handle(),
            x, vertical[0], vertical[1], vertical[2]))
    }
}
/// # Safety
/// Actual declaring APP span/independent code remain valid through all method
/// and foreign release returns. The selected span captures no enclosing View.
// API: C:android.text.style.DynamicDrawableSpan#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_dynamic_drawable_span_sdk_new(alignment: i32, operations: *const Operations, output: *mut Reference) -> *mut c_void {
    finish((|| { let operations = operations.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let value = Arc::new_cyclic(|same| DynamicDrawableSpan { operations, alignment, cache: Mutex::new(None), same: same.clone() });
        output.write(crate::native_spannable::sdk::span_reference(Span::new(value).rooted()?)); Ok(()) })())
}
unsafe fn with<T>(value: *const Reference, body: impl FnOnce(&DynamicDrawableSpan) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let span = crate::native_spannable::sdk::acquire_span(value)?;
    span.call(|span| body(span.as_any().downcast_ref::<DynamicDrawableSpan>()
        .ok_or_else(|| unpaired("same actual declaring DynamicDrawableSpan parent required"))?))
}
/// # Safety
/// Same original superclass receiver/nullable FMI, synchronous Paint/Text sources.
// API: M:android.text.style.DynamicDrawableSpan#getSize(android.graphics.Paint,CharSequence,int,int,android.graphics.Paint.FontMetricsInt)
#[no_mangle]
pub unsafe extern "C" fn native_dynamic_drawable_span_sdk_super_size(value: *const Reference, metrics: *const Reference, output: *mut i32) -> *mut c_void {
    finish(with(value, |span| { let metrics = metrics.as_ref().map(|value| font_metrics_sdk::acquire(value)).transpose()?;
        output.write(span.super_size(metrics.as_ref())?); Ok(()) }))
}
/// # Safety
/// Same original superclass receiver, actual Canvas and Paint sources.
// API: M:android.text.style.DynamicDrawableSpan#draw(android.graphics.Canvas,CharSequence,int,int,float,int,int,int,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_dynamic_drawable_span_sdk_super_draw(value: *const Reference, canvas: *const native_canvas_sdk_abi::Canvas,
    paint: *mut c_void, x: f32, top: i32, baseline: i32, bottom: i32) -> *mut c_void {
    finish(with(value, |span| { let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let lease = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas.as_reference())?;
        span.super_draw(&lease.borrowed(), paint, x, [top, baseline, bottom]) }))
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> { if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) } }
fn finish(value: Result<(), CallbackFailure>) -> *mut c_void { value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message)) }
