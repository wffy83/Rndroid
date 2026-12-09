// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Same-object Paint handles; mutable state and final destruction remain in Framework.
#![deny(warnings)]
#![deny(missing_docs)]

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_typeface_client::Typeface;
use std::mem::MaybeUninit;
use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn native_graphics_paint_create(flags: u32, output: *mut PaintApiReference)
        -> *mut c_void;
    fn native_graphics_paint_set_color(paint: *mut c_void, color: u32);
    fn native_graphics_paint_get_color(paint: *const c_void) -> u32;
    fn native_graphics_paint_get_text_size(paint: *const c_void) -> f32;
    fn native_graphics_paint_set_text_size(paint: *mut c_void, size: f32);
    fn native_graphics_paint_set_fake_bold_text(paint: *mut c_void, bold: bool);
    fn native_graphics_paint_set_text_skew_x(paint: *mut c_void, skew: f32);
    fn native_graphics_paint_set_text_scale_x(paint: *mut c_void, scale: f32);
    fn native_graphics_paint_get_typeface(paint: *const c_void, output: *mut Reference) -> bool;
    fn native_graphics_paint_set_typeface(paint: *mut c_void, typeface: *const Reference)
        -> *mut c_void;
    fn native_graphics_paint_set_style(paint: *mut c_void, style: i32);
    fn native_graphics_paint_set_stroke_width(paint: *mut c_void, width: f32);
}

/// One original Paint API object. A getter alias keeps the original allocating
/// object's source; it never copies Paint fields or destroys that source's peer.
/// All aliases borrow the original owner's synchronized state.
#[derive(Clone)]
pub struct Paint(NonNull<c_void>,Reference);
#[path = "font_metrics_client.rs"]
mod font_metrics_client;
pub use font_metrics_client::{FontMetricsInt, font_metrics_int_from_borrowed, color_from_borrowed};
mod api_reference;
pub use api_reference::PaintApiReference;
impl std::fmt::Debug for Paint{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.debug_tuple("Paint").field(&self.0).finish()
    }
}
/// Original mutable FontMetrics return object's unrounded float fields.
#[derive(Clone,Copy,Debug,Default)]
pub struct FontMetrics{
    /// Highest glyph extent.
    pub top:f32,
    /// Recommended ascent.
    pub ascent:f32,
    /// Recommended descent.
    pub descent:f32,
    /// Lowest glyph extent.
    pub bottom:f32,
    /// Recommended leading.
    pub leading:f32,
}
/// Same original Xfermode object installed into Paint, not a copied mode field.
#[derive(Clone)]
pub struct Xfermode(Reference);
/// Same original retained MaskFilter object.
#[derive(Clone)]
pub struct MaskFilter(SharedReference);
/// Original BlurMaskFilter instance, sharing the actual base MaskFilter peer.
pub struct BlurMaskFilter(MaskFilter);
/// Original BlurMaskFilter.Blur native values.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum Blur{
    /// Blurs inside and outside.
    Normal=0,
    /// Solid inside, blur outside.
    Solid=1,
    /// Draw only outside blur.
    Outer=2,
    /// Draw only inside blur.
    Inner=3,
}
impl BlurMaskFilter{
    /// Same mature native constructor; null style and native IAE remain distinct.
    pub fn new(radius:f32,style:Option<Blur>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_blur_mask_filter_sdk_new(radius:f32,style:i32,present:bool,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();let failure=unsafe{native_blur_mask_filter_sdk_new(radius,
            style.map_or(0,|style|style as i32),style.is_some(),output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(MaskFilter(unsafe{SharedReference::from_owned(output.assume_init())})))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Same original object through its public superclass argument.
    pub fn as_mask_filter(&self)->&MaskFilter{&self.0}
}
/// Original PorterDuffXfermode subclass API object.
pub struct PorterDuffXfermode(Xfermode);
impl PorterDuffXfermode{
    /// Original constructor, preserving null Mode failure before publication.
    pub fn new(mode:Option<PorterDuffMode>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_porter_duff_xfermode_sdk_new(mode:i32,present:bool,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{native_porter_duff_xfermode_sdk_new(mode.map_or(0,|mode|mode as i32),
            mode.is_some(),output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(Xfermode(unsafe{output.assume_init()})))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// The SAME object viewed through its original superclass argument.
    pub fn as_xfermode(&self)->&Xfermode{&self.0}
}
/// Original PorterDuff native enum values used by the constructor API.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum PorterDuffMode{
    /// Clears destination.
    Clear=0,
    /// Uses source.
    Src=1,
    /// Uses destination.
    Dst=2,
    /// Source over destination.
    SrcOver=3,
    /// Destination over source.
    DstOver=4,
    /// Source within destination.
    SrcIn=5,
    /// Destination within source.
    DstIn=6,
    /// Source outside destination.
    SrcOut=7,
    /// Destination outside source.
    DstOut=8,
    /// Source atop destination.
    SrcAtop=9,
    /// Destination atop source.
    DstAtop=10,
    /// Exclusive-or.
    Xor=11,
    /// Adds channels.
    Add=12,
    /// Multiplies channels.
    Multiply=13,
    /// Screen blend.
    Screen=14,
    /// Overlay blend.
    Overlay=15,
    /// Selects darker channels.
    Darken=16,
    /// Selects lighter channels.
    Lighten=17,
}
// SAFETY: The original retained Paint owner synchronizes every alias, including
// its native drawing borrow. All issued references permit retain/release on a worker.
unsafe impl Send for Paint {}
unsafe impl Sync for Paint {}

impl Paint {
    /// Original native filter-bitmap flag mutation on this serialized Paint.
    pub fn set_filter_bitmap(&mut self,enabled:bool){
        extern "C"{fn native_graphics_paint_set_filter_bitmap(paint:*mut c_void,enabled:bool);}
        unsafe{native_graphics_paint_set_filter_bitmap(self.0.as_ptr(),enabled);}
    }
    /// Original native anti-alias flag mutation, not another Paint flags cache.
    pub fn set_anti_alias(&mut self,enabled:bool){
        extern "C"{fn native_graphics_paint_set_anti_alias(paint:*mut c_void,enabled:bool);}
        unsafe{native_graphics_paint_set_anti_alias(self.0.as_ptr(),enabled);}
    }
    /// Same nullable ColorFilter field; native realization remains lazy.
    pub fn set_color_filter(&mut self,filter:Option<&native_graphics_color_filter_client::ColorFilter>)
        ->Result<Option<native_graphics_color_filter_client::ColorFilter>,CallbackFailure>{
        extern "C"{fn native_graphics_paint_set_color_filter(paint:*mut c_void,filter:*const Reference)->*mut c_void;}
        let failure=unsafe{native_graphics_paint_set_color_filter(self.0.as_ptr(),
            filter.map_or(std::ptr::null(),|filter|filter.as_reference()))};
        if failure.is_null(){Ok(filter.cloned())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Returns the same original nullable class object held by this Paint.
    pub fn color_filter(&self)->Option<native_graphics_color_filter_client::ColorFilter>{
        extern "C"{fn native_graphics_paint_get_color_filter(paint:*const c_void,output:*mut Reference)->bool;}
        let mut output=MaybeUninit::uninit();
        unsafe{native_graphics_paint_get_color_filter(self.0.as_ptr(),output.as_mut_ptr())
            .then(||native_graphics_color_filter_client::ColorFilter::from_owned_reference(output.assume_init()))}
    }
    /// Original no-argument getFontMetrics, not rounded FontMetricsInt values.
    pub fn font_metrics(&mut self)->FontMetrics{
        extern "C"{fn native_graphics_paint_get_font_metrics(paint:*mut c_void,output:*mut f32);}
        let mut fields=[0.0;5];
        unsafe{native_graphics_paint_get_font_metrics(self.0.as_ptr(),fields.as_mut_ptr());}
        FontMetrics{top:fields[0],ascent:fields[1],descent:fields[2],bottom:fields[3],leading:fields[4]}
    }
    /// Original same-peer Paint letter-spacing setter, without TextView layout side effects.
    pub fn set_letter_spacing(&mut self,value:f32){
        extern "C"{fn native_graphics_paint_set_letter_spacing(paint:*mut c_void,value:f32);}
        unsafe{native_graphics_paint_set_letter_spacing(self.0.as_ptr(),value);}
    }
    /// Original whole String overload, including nullable input and original CF.
    pub fn measure_string(&mut self,text:Option<&[u16]>)->Result<f32,CallbackFailure>{
        extern "C"{fn native_graphics_paint_measure_string(paint:*mut c_void,text:*const u16,
            length:usize,present:bool,output:*mut f32)->*mut c_void;}
        let mut output=0.0;let failure=unsafe{native_graphics_paint_measure_string(self.0.as_ptr(),
            text.map_or(std::ptr::null(),|v|v.as_ptr()),text.map_or(0,|v|v.len()),text.is_some(),&mut output)};
        if failure.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original String bounds for the full argument, with the canonical Paint peer.
    pub fn string_bounds(&self, text: &[u16]) -> Result<[i32; 4], CallbackFailure> {
        extern "C" {
            fn native_graphics_paint_string_bounds(paint: *const c_void, text: *const u16,
                length: usize, output: *mut [i32; 4]) -> *mut c_void;
        }
        let mut output = [0; 4];
        let failure = unsafe { native_graphics_paint_string_bounds(self.0.as_ptr(),
            text.as_ptr(), text.len(), &mut output) };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original nullable same MaskFilter argument and return value.
    pub fn set_mask_filter(&mut self,value:Option<&MaskFilter>)->Result<Option<MaskFilter>,CallbackFailure>{
        extern "C"{fn native_graphics_paint_set_mask_filter(paint:*mut c_void,value:*const Reference)->*mut c_void;}
        let failure=unsafe{native_graphics_paint_set_mask_filter(self.0.as_ptr(),
            value.map_or(std::ptr::null(),|value|value.0.as_reference()))};
        if failure.is_null(){Ok(value.cloned())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original shadow-layer int overload; class fields commit in shared owner.
    pub fn set_shadow_layer(&mut self,radius:f32,dx:f32,dy:f32,color:u32)->Result<(),CallbackFailure>{
        extern "C"{fn native_graphics_paint_set_shadow_layer(paint:*mut c_void,radius:f32,
            dx:f32,dy:f32,color:u32)->*mut c_void;}
        let failure=unsafe{native_graphics_paint_set_shadow_layer(self.0.as_ptr(),radius,dx,dy,color)};
        if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original clearShadowLayer delegates even for zero radius/color.
    pub fn clear_shadow_layer(&mut self)->Result<(),CallbackFailure>{self.set_shadow_layer(0.0,0.0,0.0,0)}
    /// Installs and returns the original nullable Xfermode object.
    pub fn set_xfermode(&mut self,mode:Option<&Xfermode>)->Result<Option<Xfermode>,CallbackFailure>{
        extern "C"{fn native_graphics_paint_set_xfermode(paint:*mut c_void,mode:*const Reference)->*mut c_void;}
        let failure=unsafe{native_graphics_paint_set_xfermode(self.0.as_ptr(),mode.map_or(std::ptr::null(),|mode|&mode.0))};
        if failure.is_null(){Ok(mode.cloned())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original copy constructor; copies native/class fields but no new locale adjustment.
    pub fn copy_of(source:&Self)->Result<Self,CallbackFailure> {
        extern "C" {fn native_graphics_paint_copy(source:*const c_void,output:*mut PaintApiReference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let failure=unsafe {native_graphics_paint_copy(source.0.as_ptr(),output.as_mut_ptr())};
        if failure.is_null(){Ok(unsafe{Self::from_api_reference(output.assume_init())})}
        else {Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original native dither flag mutation on this unique serialized Paint.
    pub fn set_dither(&mut self,dither:bool) {
        extern "C" {fn native_graphics_paint_set_dither(paint:*mut c_void,dither:bool);}
        unsafe {native_graphics_paint_set_dither(self.0.as_ptr(),dither);}
    }
    /// Original setAlpha, including shared Color evaluation before native change.
    pub fn set_alpha(&mut self,alpha:i32)->Result<(),CallbackFailure> {
        extern "C" { fn native_graphics_paint_set_alpha(paint:*mut c_void,alpha:i32)->*mut c_void; }
        let failure=unsafe {native_graphics_paint_set_alpha(self.0.as_ptr(),alpha)};
        if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original Paint.getAlpha reads its same owner Color/Math result.
    pub fn alpha(&self)->i32{
        extern "C"{fn native_graphics_paint_alpha(paint:*const c_void)->i32;}
        unsafe{native_graphics_paint_alpha(self.0.as_ptr())}
    }
    /// Assigns and returns the SAME nullable Shader; native creation remains lazy.
    pub fn set_shader(&mut self,shader:Option<&native_graphics_shader_client::Shader>)
        ->Result<Option<native_graphics_shader_client::Shader>,CallbackFailure> {
        extern "C" { fn native_graphics_paint_set_shader(paint:*mut c_void,shader:*const Reference)->*mut c_void; }
        let failure=unsafe {native_graphics_paint_set_shader(self.0.as_ptr(),
            shader.map_or(std::ptr::null(),|shader|shader.as_reference()))};
        if failure.is_null(){Ok(shader.cloned())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Reads the same nullable mTypeface, transferring one retained API reference.
    pub fn typeface(&self) -> Option<Typeface> {
        let mut output = MaybeUninit::uninit();
        // SAFETY: Same live Paint; output is initialized exactly when present is true.
        let present = unsafe { native_graphics_paint_get_typeface(self.0.as_ptr(), output.as_mut_ptr()) };
        present.then(|| unsafe { Typeface::from_owned_reference(output.assume_init()) })
    }
    /// Sets the native borrowed face before committing mTypeface, then returns the same argument.
    pub fn set_typeface(&mut self, value: Option<&Typeface>)
        -> Result<Option<Typeface>, CallbackFailure> {
        // SAFETY: Both API leases cover the synchronous native mutation and owner commit.
        let failure = unsafe { native_graphics_paint_set_typeface(self.0.as_ptr(),
            value.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference)) };
        if failure.is_null() { Ok(value.cloned()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrows the allocating owner's API handle for an exclusive same-platform operation.
    /// This is not the HWUI Paint pointer and grants no access to the owner's Rust layout.
    /// The pointer is valid only during this SDK lease and its exclusive borrow.
    pub fn as_native_handle(&mut self) -> *mut c_void { self.0.as_ptr() }
    /// Borrows this same SDK Paint handle as a read-only original Paint.set source.
    /// The opaque pointer is not the HWUI receiver and never transfers ownership.
    pub fn as_borrowed_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Reads the text size stored in the original native SkFont.
    pub fn text_size(&self) -> f32 {
        // SAFETY: This same unique Paint is retained throughout the synchronous read.
        unsafe { native_graphics_paint_get_text_size(self.0.as_ptr()) }
    }
    /// Sets text size with the original HWUI nonnegative-value guard.
    pub fn set_text_size(&mut self, size: f32) {
        // SAFETY: Exclusive live Paint for the synchronous native mutation.
        unsafe { native_graphics_paint_set_text_size(self.0.as_ptr(), size) };
    }
    /// Sets fake bold in the same native SkFont, without copying Typeface or font state.
    pub fn set_fake_bold_text(&mut self, bold: bool) {
        // SAFETY: Exclusive live Paint for the synchronous native mutation.
        unsafe { native_graphics_paint_set_fake_bold_text(self.0.as_ptr(), bold) };
    }
    /// Sets the original native SkFont's horizontal skew.
    pub fn set_text_skew_x(&mut self, skew: f32) {
        // SAFETY: Exclusive live Paint for the synchronous native mutation.
        unsafe { native_graphics_paint_set_text_skew_x(self.0.as_ptr(), skew) };
    }
    /// Sets the original native SkFont's horizontal text scale.
    pub fn set_text_scale_x(&mut self, scale: f32) {
        // SAFETY: Exclusive live Paint for the synchronous native mutation.
        unsafe { native_graphics_paint_set_text_scale_x(self.0.as_ptr(), scale) };
    }
    /// Reads this same Paint's actual framework sRGB color; no tint/renderer metadata substitute.
    pub fn color(&self) -> u32 {
        // SAFETY: The unique Paint allocation is retained and shared-borrowed synchronously.
        unsafe { native_graphics_paint_get_color(self.0.as_ptr()) }
    }
    /// Selects fill style in this same original native Paint.
    pub fn set_fill_style(&mut self){
        // FILL is the original enum's native value zero.
        unsafe{native_graphics_paint_set_style(self.0.as_ptr(),0);}
    }
    /// Original Paint.Style.FILL_AND_STROKE.
    pub fn set_fill_and_stroke_style(&mut self) {
        unsafe { native_graphics_paint_set_style(self.0.as_ptr(), 2); }
    }
    /// Selects stroke style in the original native Paint.
    pub fn set_stroke_style(&mut self) {
        // SAFETY: Exclusive live Paint; STROKE is original style value 1.
        unsafe { native_graphics_paint_set_style(self.0.as_ptr(), 1) };
    }

    /// Sets width; negative values and NaN are ignored by original SkPaint.
    pub fn set_stroke_width(&mut self, width: f32) {
        // SAFETY: Exclusive live Paint for this synchronous call.
        unsafe { native_graphics_paint_set_stroke_width(self.0.as_ptr(), width) };
    }
    /// Selects the original round stroke join.
    pub fn set_round_stroke_join(&mut self) {
        extern "C" { fn native_graphics_paint_set_stroke_join(paint: *mut c_void, join: i32); }
        unsafe { native_graphics_paint_set_stroke_join(self.0.as_ptr(), 1); }
    }

    /// Sets the original stroke miter limit.
    pub fn set_stroke_miter(&mut self, limit: f32) {
        extern "C" { fn native_graphics_paint_set_stroke_miter(paint: *mut c_void, miter: f32); }
        unsafe { native_graphics_paint_set_stroke_miter(self.0.as_ptr(), limit); }
    }

    /// Sets the sRGB packed ARGB color, including the original framework color value.
    pub fn set_color(&mut self, color: u32) {
        // SAFETY: Exclusive access to a live Paint handle for this synchronous call.
        unsafe { native_graphics_paint_set_color(self.0.as_ptr(), color) };
    }
    /// Constructs original Paint, including hidden flags and adjusted text locales.
    pub fn new(flags: u32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // SAFETY: Output is written only on success; failure transfers exactly
        // one original CF and no Paint. This SDK lease adopts one owner handle.
        let failure = unsafe { native_graphics_paint_create(flags, output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(unsafe { Self::from_api_reference(output.assume_init()) })
    }
}


impl Paint{
    /// Adopts one same-owner getter alias; never destroys the original peer
    /// while its independently retained TextPaint source still owns it.
    /// # Safety
    /// Frame issued the nonnull handle and its paired lifetime source together.
    /// The source retains that original Paint and can be released on any thread.
    pub unsafe fn from_api_reference(value:PaintApiReference)->Self{
        Self(NonNull::new_unchecked(value.handle),value.source)
    }
}


impl Paint {
    /// Retains this same allocating Paint/TextPaint; it does not copy fields or the HWUI peer.
    pub fn as_api_reference(&self)->PaintApiReference {
        PaintApiReference{handle:self.0.as_ptr(),source:self.1.clone()}
    }
}
