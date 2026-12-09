// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TintedDrawableSpan, using DynamicDrawableSpan's SAME Frame parent.
//! No Context is stored after construction and no View is captured by the span.
use native_application_abi::{Reference, SharedReference};
use native_drawable_client::Drawable;
use native_dynamic_drawable_span_abi::Operations;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::{ffi::c_void, mem::MaybeUninit, sync::{Arc, Mutex}};
struct Fields { drawable: Option<Drawable>, old_tint: u32 }
struct TintedDrawableSpan { fields: Mutex<Fields> }
/// Original Span object, not an APP copy of its Framework text/span state.
pub struct Span(Reference);
impl Span {
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// # Safety
    /// Same incoming Context and serialized original resource/graphics owner.
    pub unsafe fn new(context: &ConstructorContext, resource: u32) -> Result<Self, CallbackFailure> {
        let value = Arc::new(TintedDrawableSpan { fields: Mutex::new(Fields { drawable: None, old_tint: 0 }) });
        let methods = Operations { instance: unsafe { SharedReference::from_owned(
            Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(), retain, release))
        },
             get_drawable, size, draw };
        extern "C" { fn native_dynamic_drawable_span_sdk_new(alignment: i32, methods: *const Operations, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        unsafe { check(native_dynamic_drawable_span_sdk_new(0, &methods, output.as_mut_ptr())) }?;
        let parent = unsafe { output.assume_init() };
        {
            let drawable = context.drawable(resource)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.mutate()?;
            value.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable = Some(drawable.clone());
            value.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).old_tint = 0;
            unsafe { drawable.set_tint(0) }?;
        }
        Ok(Self(parent))
    }
}
impl TintedDrawableSpan {
    fn drawable(&self) -> Result<Drawable, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
// API: C:android.text.style.DynamicDrawableSpan#<init>(int)
unsafe extern "C" fn retain(data: *const c_void) { unsafe { Arc::increment_strong_count(data.cast::<TintedDrawableSpan>()) }; }
// API: C:android.text.style.DynamicDrawableSpan#<init>(int)
unsafe extern "C" fn release(data: *const c_void) { drop(unsafe { Arc::from_raw(data.cast::<TintedDrawableSpan>()) }); }
// API: M:android.text.style.DynamicDrawableSpan#getDrawable()
unsafe extern "C" fn get_drawable(data: *const c_void, present: *mut bool, output: *mut Reference) -> *mut c_void {
    crate::ffi::invoke(|| { let this = unsafe { &*data.cast::<TintedDrawableSpan>() };
        let drawable = this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable.clone();
        unsafe { present.write(drawable.is_some()) }; if let Some(drawable) = drawable { unsafe { output.write(drawable.as_reference().clone()) }; }
        Ok(()) })
}
// API: M:android.text.style.DynamicDrawableSpan#getSize(android.graphics.Paint,CharSequence,int,int,android.graphics.Paint.FontMetricsInt)
unsafe extern "C" fn size(data: *const c_void, parent: *const Reference, paint: *mut c_void, metrics: *const Reference, output: *mut i32) -> *mut c_void {
    crate::ffi::invoke(|| { let this = unsafe { &*data.cast::<TintedDrawableSpan>() };
        let metrics = match unsafe { metrics.as_ref() } {
            Some(value) => unsafe { native_graphics_paint_client::FontMetricsInt::from_reference(value.clone()) },
            None => unsafe { native_graphics_paint_client::font_metrics_int_from_borrowed(paint) }?,
        };
        let values = metrics.fields()?;
        let size = values[3].wrapping_sub(values[0]);
        this.drawable()?.set_bounds([0, 0, size, size])?;
        extern "C" { fn native_dynamic_drawable_span_sdk_super_size(parent: *const Reference, metrics: *const Reference, output: *mut i32) -> *mut c_void; }
        unsafe { check(native_dynamic_drawable_span_sdk_super_size(parent, metrics.as_reference(), output)) }
    })
}
// API: M:android.text.style.DynamicDrawableSpan#draw(android.graphics.Canvas,CharSequence,int,int,float,int,int,int,android.graphics.Paint)
unsafe extern "C" fn draw(data: *const c_void, parent: *const Reference, canvas: &native_canvas_sdk_abi::Canvas,
    paint: *mut c_void, x: f32, top: i32, baseline: i32, bottom: i32) -> *mut c_void {
    crate::ffi::invoke(|| { let this = unsafe { &*data.cast::<TintedDrawableSpan>() };
        let color = unsafe { native_graphics_paint_client::color_from_borrowed(paint) };
        let changed = { let mut fields = this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.old_tint != color { fields.old_tint = color; true } else { false } };
        if changed { unsafe { this.drawable()?.set_tint(color) }?; }
        extern "C" { fn native_dynamic_drawable_span_sdk_super_draw(parent: *const Reference, canvas: *const native_canvas_sdk_abi::Canvas,
            paint: *mut c_void, x: f32, top: i32, baseline: i32, bottom: i32) -> *mut c_void; }
        unsafe { check(native_dynamic_drawable_span_sdk_super_draw(parent, canvas, paint, x, top, baseline, bottom)) }
    })
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
