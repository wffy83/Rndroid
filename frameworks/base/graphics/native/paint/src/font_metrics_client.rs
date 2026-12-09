// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless APIs over the actual original FontMetricsInt object and fields.
use crate::Paint;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Same mutable original metric object, never a client metrics cache.
#[derive(Clone)]
pub struct FontMetricsInt(Reference);
impl FontMetricsInt {
    /// # Safety
    /// One retained canonical result/argument from the same FontMetricsInt issuer.
    pub unsafe fn from_reference(value: Reference) -> Self { Self(value) }
    /// Same original public object passed to its inherited span APIs.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Reads top/ascent/descent/bottom/leading from their same original fields.
    pub fn fields(&self) -> Result<[i32; 5], CallbackFailure> {
        extern "C" { fn native_graphics_font_metrics_int_fields_sdk(value: *const Reference, output: *mut i32) -> *mut c_void; }
        unsafe { let mut output = [0; 5]; check(native_graphics_font_metrics_int_fields_sdk(&self.0, output.as_mut_ptr()))?; Ok(output) }
    }
}
impl Paint {
    /// Original no-arg method returning a new real FontMetricsInt.
    pub fn font_metrics_int(&mut self) -> Result<FontMetricsInt, CallbackFailure> {
        extern "C" { fn native_graphics_paint_font_metrics_int_sdk(paint: *mut c_void, output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit();
            check(native_graphics_paint_font_metrics_int_sdk(self.as_native_handle(), output.as_mut_ptr()))?;
            Ok(FontMetricsInt(output.assume_init())) }
    }
}
/// Same Paint API method on an original span callback's synchronous borrowed
/// handle. This creates only its original FontMetricsInt result, not an owned
/// Paint wrapper; no Paint handle is retained or destroyed by this function.
/// # Safety
/// Original non-null Paint API handle is exclusively live through this call.
pub unsafe fn font_metrics_int_from_borrowed(paint: *mut c_void) -> Result<FontMetricsInt, CallbackFailure> {
    extern "C" { fn native_graphics_paint_font_metrics_int_sdk(paint: *mut c_void, output: *mut Reference) -> *mut c_void; }
    let mut output = MaybeUninit::uninit();
    check(native_graphics_paint_font_metrics_int_sdk(paint, output.as_mut_ptr()))?;
    Ok(FontMetricsInt(output.assume_init()))
}
/// Same original Paint.getColor, without creating/adopting another Paint.
/// # Safety
/// Original non-null serialized Paint is borrowed only for this synchronous read.
pub unsafe fn color_from_borrowed(paint: *const c_void) -> u32 {
    extern "C" { fn native_graphics_paint_get_color(paint: *const c_void) -> u32; }
    native_graphics_paint_get_color(paint)
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) }
}
