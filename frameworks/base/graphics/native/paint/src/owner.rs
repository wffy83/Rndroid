// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Paint constructor and process-shared locale cache, backed by original HWUI.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_shader;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_typeface;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path_effect;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use native_locale_list_client::LocaleList;
use native_application_abi::Reference;
use crate::native_graphics_typeface::Typeface;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard};
mod ownership;
pub use ownership::SharedPaint;
mod api_reference;
pub use api_reference::PaintApiReference;
mod styles;
/// Original same-object FontMetricsInt API projection.
pub mod font_metrics_sdk;
pub use styles::*;
mod text_measurement;
pub use text_measurement::*;
mod sequence;
pub use sequence::*;
mod effects;
pub use effects::*;
mod text_bounds;
pub use text_bounds::text_bounds;

/// Original Paint.setLetterSpacing on this same peer; no TextView relayout is
/// performed by this lower-level API (the caller's later TextView setter does it).
/// # Safety
/// Same exclusively borrowed live Paint/TextPaint alias on its graphics owner.
// API: M:android.graphics.Paint#setLetterSpacing(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_letter_spacing(paint:*mut c_void,value:f32){
    set_letter_spacing(paint,value);
}
/// Original whole-String measurement. Its valid [0,length) input reaches the
/// same original doTextAdvances as the char[] overload, with the same pointer,
/// run/context, bidi and normal-only compatibility-size restoration. There is
/// no temporary char[]/APP text engine or inferred glyph-width algorithm.
/// # Safety
/// Same serialized live Paint; nullable immutable UTF16 String span is borrowed
/// through the mature native call and output is initialized only on success.
// API: M:android.graphics.Paint#measureText(String)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_measure_string(paint:*mut c_void,text:*const u16,
    length:usize,present:bool,output:*mut f32)->*mut c_void{
    let text=present.then(||if length==0{&[][..]}else{std::slice::from_raw_parts(text,length)});
    let result=measure_text(paint,text,[0,length as i32]);
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(original)=>original.into_owned_handle()}
}

/// Same Paint.getFontMetrics no-argument overload's five unrounded fields.
/// # Safety
/// paint is this same original exclusively borrowed SDK object and output has
/// capacity for the original top/ascent/descent/bottom/leading fields.
// API: M:android.graphics.Paint#getFontMetrics()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_get_font_metrics(paint:*mut c_void,output:*mut f32){
    extern "C"{
        // ABI-INTEROP: PaintGlue::getFontMetrics
        fn native_hwui_paint_font_metrics_float(value:*mut c_void,output:*mut f32);
    }
    native_hwui_paint_font_metrics_float(lock_paint(paint).native.0.as_ptr(),output);
}

/// Original int shadow-color overload delegates to the same ColorLong owner
/// path, including ColorSpace/native resolution and post-native field commit.
/// # Safety
/// paint is this same original exclusively borrowed Paint SDK object.
// API: M:android.graphics.Paint#setShadowLayer(float,float,float,int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_shadow_layer(paint:*mut c_void,
    radius:f32,dx:f32,dy:f32,color:u32)->*mut c_void{
    set_shadow_layer(paint,ShadowLayer{radius,dx,dy,color:(color as u64)<<32})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: C:android.graphics.PorterDuffXfermode#<init>(android.graphics.PorterDuff.Mode)
unsafe extern "C" fn retain_xfermode(value:*const c_void){Arc::increment_strong_count(value.cast::<Xfermode>());}
// API: C:android.graphics.PorterDuffXfermode#<init>(android.graphics.PorterDuff.Mode)
unsafe extern "C" fn release_xfermode(value:*const c_void){drop(Arc::from_raw(value.cast::<Xfermode>()));}
/// Original PorterDuffXfermode object, not a mode-only replacement installed
/// separately for every Paint use. The same object is retained by mXfermode.
/// # Safety
/// output is exclusive and mode is an original nullable PorterDuff.Mode enum.
// API: C:android.graphics.PorterDuffXfermode#<init>(android.graphics.PorterDuff.Mode)
#[no_mangle]
pub unsafe extern "C" fn native_porter_duff_xfermode_sdk_new(mode:i32,present:bool,
    output:*mut Reference)->*mut c_void{
    if !present{return native_throwable_sdk::null_pointer_failure().into_owned_handle();}
    if !(0..=17).contains(&mode){return CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,"Native PorterDuff.Mode is not its original enum value")).into_owned_handle();}
    let mode=Arc::new(Xfermode::from_mode(mode));
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(mode).cast(),retain_xfermode,release_xfermode, XFERMODE_REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original nullable setXfermode, preserving the SAME object and native-before-
/// field mutation, including the original equal-mode native setter fast path.
/// # Safety
/// paint is live/exclusive; mode is a borrowed actual original SDK object.
// API: M:android.graphics.Paint#setXfermode(android.graphics.Xfermode)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_xfermode(paint:*mut c_void,
    mode:*const Reference)->*mut c_void{
    let mode=match mode.as_ref(){None=>None,Some(reference)=>{
        if !reference.has_class(XFERMODE_REFERENCE_CLASS.identity()){
            return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Native Xfermode argument is not its original API object")).into_owned_handle();
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Xfermode>());
        Some(Arc::from_raw(reference.as_ptr().cast::<Xfermode>()))
    }};
    set_xfermode(paint,mode);
    std::ptr::null_mut()
}

extern "C"{
    // ABI-INTEROP: SkMaskFilterGlue::createBlur
    fn native_hwui_blur_mask_filter_create(radius:f32,style:i32)->*mut c_void;
}
// API: C:android.graphics.BlurMaskFilter#<init>(float,android.graphics.BlurMaskFilter.Blur)
unsafe extern "C" fn retain_mask_filter(value:*const c_void){Arc::increment_strong_count(value.cast::<MaskFilter>());}
// API: C:android.graphics.BlurMaskFilter#<init>(float,android.graphics.BlurMaskFilter.Blur)
unsafe extern "C" fn release_mask_filter(value:*const c_void){drop(Arc::from_raw(value.cast::<MaskFilter>()));}
/// Original BlurMaskFilter constructor and mature native-null IAE producer.
/// # Safety
/// style is an original nullable enum and output is exclusive SDK storage.
// API: C:android.graphics.BlurMaskFilter#<init>(float,android.graphics.BlurMaskFilter.Blur)
#[no_mangle]
pub unsafe extern "C" fn native_blur_mask_filter_sdk_new(radius:f32,style:i32,present:bool,
    output:*mut Reference)->*mut c_void{
    if !present{return native_throwable_sdk::null_pointer_failure().into_owned_handle();}
    if !(0..=3).contains(&style){return CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,"Native Blur is not its original enum value")).into_owned_handle();}
    let native=native_hwui_blur_mask_filter_create(radius,style);
    if native.is_null(){return native_throwable_sdk::illegal_argument_message(None).into_owned_handle();}
    let value=Arc::new(MaskFilter::from_native_owned(native));
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain_mask_filter,release_mask_filter, MASK_FILTER_REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original same-object MaskFilter setter; SkPaint's native retain precedes
/// the Java-equivalent field and same argument return.
/// # Safety
/// paint is live/exclusive; mode borrows an original same-owner MaskFilter.
// API: M:android.graphics.Paint#setMaskFilter(android.graphics.MaskFilter)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_mask_filter(paint:*mut c_void,
    value:*const Reference)->*mut c_void{
    let value=match value.as_ref(){None=>None,Some(reference)=>{
        if !reference.has_class(MASK_FILTER_REFERENCE_CLASS.identity()){
            return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Native MaskFilter argument is not its original API object")).into_owned_handle();
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<MaskFilter>());
        Some(Arc::from_raw(reference.as_ptr().cast::<MaskFilter>()))
    }};
    set_mask_filter(paint,value);std::ptr::null_mut()
}

extern "C" {
    fn native_hwui_paint_create(flags: u32) -> *mut c_void;
    fn native_hwui_paint_destroy(paint: *mut c_void);
    fn native_hwui_paint_set_color(paint: *mut c_void, color: u32);
    // ABI-INTEROP: PaintGlue::setAlpha
    fn native_hwui_paint_set_alpha(paint: *mut c_void, alpha:i32);
    // ABI-INTEROP: PaintGlue::setDither
    fn native_hwui_paint_set_dither(paint:*mut c_void,dither:bool);
    // ABI-INTEROP: PaintGlue::initWithPaint
    fn native_hwui_paint_copy(paint:*const c_void)->*mut c_void;
    fn native_hwui_paint_set_style(paint: *mut c_void, style: i32);
    fn native_hwui_paint_set_stroke_width(paint: *mut c_void, width: f32);
    // ABI-INTEROP: PaintGlue::setStrokeJoin
    fn native_hwui_paint_set_stroke_join(paint: *mut c_void, join: i32);
    // ABI-INTEROP: PaintGlue::setStrokeMiter
    fn native_hwui_paint_set_stroke_miter(paint: *mut c_void, miter: f32);
    fn native_hwui_paint_set_path_effect(paint: *mut c_void, effect: *mut c_void);
    fn native_hwui_paint_set_color_filter(paint: *mut c_void, filter: *mut c_void);
    // ABI-INTEROP: PaintGlue::setShader
    fn native_hwui_paint_set_shader(paint: *mut c_void, shader: *mut c_void);
    fn native_hwui_paint_set_anti_alias(paint: *mut c_void, enabled: bool);
    fn native_hwui_paint_set_filter_bitmap(paint: *mut c_void, enabled: bool);
    // ABI-INTEROP: PaintGlue::getFlags
    fn native_hwui_paint_is_filter_bitmap(paint: *const c_void) -> bool;
    fn native_hwui_paint_register_locales(paint: *mut c_void, tags: *const c_char) -> u32;
    fn native_hwui_paint_set_locale_id(paint: *mut c_void, locale_id: u32);
    fn native_hwui_paint_get_text_size(paint: *const c_void) -> f32;
    fn native_hwui_paint_set_text_size(paint: *mut c_void, size: f32);
    fn native_hwui_paint_set_fake_bold_text(paint: *mut c_void, bold: bool);
    fn native_hwui_paint_set_text_skew_x(paint: *mut c_void, skew: f32);
    fn native_hwui_paint_set_text_scale_x(paint: *mut c_void, scale: f32);
    fn native_hwui_paint_set_typeface(paint: *mut c_void, typeface: *const c_void);
    fn native_hwui_paint_assign(destination: *mut c_void, source: *const c_void);
    fn native_hwui_paint_font_metrics(paint: *mut c_void, text: *const u16, length: usize,
        fallback: bool, output: *mut i32);
    fn native_hwui_paint_full_run_advance(paint: *const c_void, text: *const u16, length: usize) -> f32;
    fn native_hwui_paint_set_hyphen_edits(paint: *mut c_void, start: u32, end: u32);
}

// Paint.sCacheLock/sMinikinLocaleListIdCache, separate from Minikin's own cache.
static LOCALE_IDS: Mutex<BTreeMap<Arc<Vec<u16>>, u32>> = Mutex::new(BTreeMap::new());
const HIDDEN_DEFAULT_FLAGS: u32 = 0x100 | 0x400 | 0x02;

struct NativePaint(NonNull<c_void>);
// SAFETY: Exclusive original HWUI Paint allocation, moved only with its owning Paint.
// It has no construction-thread affinity; all setters require an exclusive owner borrow.
unsafe impl Send for NativePaint {}

impl Drop for NativePaint {
    fn drop(&mut self) {
        // SAFETY: Unique ownership; destruction never calls back into Rust.
        unsafe { native_hwui_paint_destroy(self.0.as_ptr()) };
    }
}

/// The original Framework Paint allocation consumed directly by Frame owners.
/// Its HWUI peer and mutable fields remain private to this same Paint owner.
#[derive(Clone)]
pub struct Paint(Arc<Mutex<PaintState>>);

impl std::fmt::Debug for Paint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("Paint").field(&self.as_borrowed_native_handle()).finish()
    }
}

struct PaintState {
    native: NativePaint,
    // The original mTypeface retains the same Framework object while HWUI borrows it.
    typeface: Option<Arc<Typeface>>,
    locales: Option<LocaleList>,
    _compat_scaling: f32,
    _inverse_compat_scaling: f32,
    _has_compat_scaling: bool,
    _color: u64,
    // Preserve Some(null native effect) separately from no framework effect.
    _has_path_effect: bool,
    color_filter: Option<crate::native_graphics_color_filter::ColorFilter>,
    mask_filter: Option<Arc<MaskFilter>>,
    xfermode: Option<Arc<Xfermode>>,
    native_color_filter: usize,
    shader: Option<Arc<crate::native_graphics_shader::Shader>>,
    native_shader: usize,
    bidi_flags: i32,
    font_features: Option<Arc<Vec<u16>>>,
    font_variations: Option<Arc<Vec<u16>>>,
    shadow: ShadowLayer,
}

unsafe fn lock_paint<'a>(paint: *const c_void) -> MutexGuard<'a, PaintState> {
    lock_state(&*paint.cast::<Mutex<PaintState>>())
}

fn lock_state(state: &Mutex<PaintState>) -> MutexGuard<'_, PaintState> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A native Paint borrow that covers lazy shader/filter refresh and the mature call.
/// Null Paint arguments carry no lock.
pub struct NativePaintBorrow<'a> {
    paint: Option<MutexGuard<'a, PaintState>>,
    #[cfg(native_framework_libcore)]
    shader: crate::native_graphics_shader::NativeShader,
}

impl NativePaintBorrow<'_> {
    /// The mature Paint pointer used before dropping this original owner borrow.
    pub fn as_ptr(&self) -> *const c_void {
        self.paint.as_ref().map_or(std::ptr::null(), |paint| paint.native.0.as_ptr())
    }

    /// Mutable inputs of the exact shader installed in this borrowed Paint.
    #[cfg(native_framework_libcore)]
    pub(crate) fn shader_bitmaps(&self) -> &[Arc<crate::native_bitmap::Bitmap>] {
        self.shader.bitmaps()
    }

}

/// Borrows this same original Paint, retaining the owner lock through native use.
/// # Safety
/// A nonnull handle refers to the original live Paint throughout this borrow.
/// Native calls through the result must finish before dropping it and may not
/// reenter the same Paint. Null denotes the original nullable Paint argument.
pub unsafe fn borrow_native<'a>(paint: *const c_void) -> Result<NativePaintBorrow<'a>, CallbackFailure> {
    if paint.is_null() {
        return Ok(NativePaintBorrow {
            paint: None,
            #[cfg(native_framework_libcore)]
            shader: Default::default(),
        });
    }
    let mut paint = lock_paint(paint);
    let filter_bitmap = native_hwui_paint_is_filter_bitmap(paint.native.0.as_ptr());
    let shader = match &paint.shader {
        Some(shader) => shader.native_instance(filter_bitmap)?,
        None => crate::native_graphics_shader::NativeShader::default(),
    };
    if shader.as_ptr() as usize != paint.native_shader {
        native_hwui_paint_set_shader(paint.native.0.as_ptr(), shader.as_ptr());
        paint.native_shader = shader.as_ptr() as usize;
    }
    let filter = paint.color_filter.as_ref().map_or(std::ptr::null_mut(), |filter| filter.native_instance());
    if filter as usize != paint.native_color_filter {
        paint.native_color_filter = filter as usize;
        native_hwui_paint_set_color_filter(paint.native.0.as_ptr(), filter);
    }
    Ok(NativePaintBorrow {
        paint: Some(paint),
        #[cfg(native_framework_libcore)]
        shader,
    })
}

/// Original Paint.getShader, retaining this same nullable Shader allocation.
/// # Safety
/// Same serialized live Paint API handle, not its HWUI pointer.
pub unsafe fn shader(paint: *const c_void) -> Option<Arc<crate::native_graphics_shader::Shader>> {
    lock_paint(paint).shader.clone()
}
/// Original setShader: identity change invalidates cached peer and releases
/// HWUI's old reference before committing the same object argument. Creation
/// remains deferred to the original native getter.
/// # Safety
/// Same exclusively borrowed actual Paint through this synchronous mutation.
pub unsafe fn set_shader(paint: *mut c_void, value: Option<Arc<crate::native_graphics_shader::Shader>>)
    -> Option<Arc<crate::native_graphics_shader::Shader>> {
    let mut paint = lock_paint(paint);
    let same = match (&paint.shader, &value) {
        (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a,b), _ => false,
    };
    if !same { paint.native_shader = usize::MAX; native_hwui_paint_set_shader(paint.native.0.as_ptr(), std::ptr::null_mut()); }
    paint.shader = value.clone();
    value
}

/// Original Paint.setShader API, retaining its SAME nullable Shader object.
/// # Safety
/// Paint is exclusively serialized and both borrowed original references are live.
// API: M:android.graphics.Paint#setShader(android.graphics.Shader)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_shader(paint:*mut c_void,
    shader:*const Reference)->*mut c_void {
    let result=(|| {
        let shader=shader.as_ref().map(|shader|
            crate::native_graphics_shader::sdk::from_reference(shader)).transpose()?;
        set_shader(paint,shader);
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Paint(Paint), without rerunning the default constructor/locales cache.
/// # Safety
/// The original serialized source remains retained; output is written only on success.
// API: C:android.graphics.Paint#<init>(android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_copy(source:*const c_void,output:*mut PaintApiReference)->*mut c_void {
    if source.is_null(){return native_throwable_sdk::null_pointer_failure().into_owned_handle();}
    let result = copy_paint(&lock_paint(source));
    match result {
        Ok(paint) => { output.write(ownership::reference(paint)); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

fn copy_paint(original: &PaintState) -> Result<Paint, CallbackFailure> {
    let native = NonNull::new(unsafe { native_hwui_paint_copy(original.native.0.as_ptr()) })
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let copy=PaintState {native:NativePaint(native),typeface:original.typeface.clone(),locales:original.locales.clone(),
        _compat_scaling:original._compat_scaling,_inverse_compat_scaling:original._inverse_compat_scaling,
        _has_compat_scaling:original._has_compat_scaling,_color:original._color,
        _has_path_effect:original._has_path_effect,color_filter:original.color_filter.clone(),
        mask_filter:original.mask_filter.clone(),xfermode:original.xfermode.clone(),
        // setClassVariablesFrom does not copy mNativeColorFilter. The native
        // Paint copy already retained its same SkColorFilter until next refresh.
        native_color_filter:0,shader:original.shader.clone(),native_shader:original.native_shader,
        bidi_flags:original.bidi_flags,font_features:original.font_features.clone(),
        font_variations:original.font_variations.clone(),shadow:original.shadow};
    Ok(Paint(Arc::new(Mutex::new(copy))))
}

/// Original Paint.setDither affects only the same native flag.
/// # Safety
/// Same live serialized Paint SDK allocation.
// API: M:android.graphics.Paint#setDither(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_dither(paint:*mut c_void,dither:bool) {
    native_hwui_paint_set_dither(lock_paint(paint).native.0.as_ptr(), dither);
}

/// Original framework color assignment precedes the mature native alpha setter.
/// # Safety
/// Same live, exclusively serialized Paint API handle (not the HWUI pointer).
// API: M:android.graphics.Paint#setAlpha(int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_alpha(paint:*mut c_void,alpha:i32)->*mut c_void {
    lock_paint(paint).set_alpha(alpha).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl PaintState {
    fn set_color(&mut self, color: u32) {
        unsafe { native_hwui_paint_set_color(self.native.0.as_ptr(), color); }
        self._color = u64::from(color) << 32;
    }

    fn set_typeface(&mut self, face: Option<Arc<Typeface>>) {
        unsafe { native_hwui_paint_set_typeface(self.native.0.as_ptr(),
            face.as_ref().map_or(std::ptr::null(), |face| face.native_instance())); }
        drop(std::mem::replace(&mut self.typeface, face));
    }

    fn set_path_effect(&mut self, effect: *mut c_void, present: bool) {
        unsafe { native_hwui_paint_set_path_effect(self.native.0.as_ptr(), effect); }
        self._has_path_effect = present;
    }

    /// Original Paint.setAlpha field/native commit order on this same owner allocation.
    pub fn set_alpha(&mut self, alpha: i32) -> Result<(), CallbackFailure> {
        let _space=crate::native_color_space::color_space_for_id((self._color&63) as i32)?;
        let [red,green,blue,_]=crate::native_color_space::components_for_long(self._color);
        // All current mColor producers are the original int-color overload,
        // constructor/reset and same-class assignment. They retain sRGB longs.
        // Preserve Color.pack's float arithmetic and Java int/shift behavior.
        let alpha_fraction=alpha as f32*(1.0/255.0);
        let argb=((alpha_fraction*255.0+0.5) as i32).wrapping_shl(24)
            |((red*255.0+0.5) as i32).wrapping_shl(16)
            |((green*255.0+0.5) as i32).wrapping_shl(8)
            |((blue*255.0+0.5) as i32);
        self._color=u64::from(argb as u32)<<32;
        unsafe { native_hwui_paint_set_alpha(self.native.0.as_ptr(),alpha); }
        Ok(())
    }
    /// Original getColor's admitted sRGB value, shared with the public C API.
    pub fn color(&self) -> u32 { (self._color >> 32) as u32 }
    /// Original nullable getBlendMode, resolving this same current Xfermode's value.
    pub fn blend_mode(&self) -> Option<BlendMode> {
        self.xfermode.as_ref().and_then(|value| BlendMode::from_value(value.mode()))
    }
}

/// Original Paint.getColorFilter retains the same nullable Framework object.
/// # Safety
/// Same live Paint handle, confined to its serialized original caller.
pub unsafe fn color_filter(paint: *const c_void) -> Option<crate::native_graphics_color_filter::ColorFilter> {
    lock_paint(paint).color_filter.clone()
}
/// Original Paint.getAlpha reads this same packed Color, then Math.round(float).
/// # Safety
/// Same retained Paint API allocation, serialized by the original caller.
pub unsafe fn alpha(paint:*const c_void)->i32{
    crate::native_java_math_sdk::round_float(crate::native_color_space::components_for_long(
        lock_paint(paint)._color)[3]*255.)
}
/// Original public Paint.getAlpha over this same owner allocation.
/// # Safety
/// The original Paint remains retained and serialized through return.
// API: M:android.graphics.Paint#getAlpha()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_alpha(paint:*const c_void)->i32{alpha(paint)}
/// Original Paint.setColorFilter commits the object and invalidates its native cache only.
/// Native attachment remains deferred until original getNativeInstance.
/// # Safety
/// Same exclusively borrowed Paint allocation through this synchronous mutation.
pub unsafe fn set_color_filter(paint: *mut c_void, value: Option<crate::native_graphics_color_filter::ColorFilter>) {
    let mut paint = lock_paint(paint);
    let same = match (&paint.color_filter, &value) {
        (None, None) => true, (Some(a), Some(b)) => a.same_instance(b), _ => false,
    };
    if !same { paint.native_color_filter = usize::MAX; }
    paint.color_filter = value;
}
/// Original setColorFilter field write and lazy-native invalidation.
/// # Safety
/// Same live serialized Paint; nullable filter borrows its original issuer.
// API: M:android.graphics.Paint#setColorFilter(android.graphics.ColorFilter)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_color_filter(paint:*mut c_void,filter:*const Reference)->*mut c_void{
    let result=(||{
        let filter=filter.as_ref().map(|filter|crate::native_graphics_color_filter::sdk::acquire(filter)
            .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ColorFilter capability has the wrong original issuer")))).transpose()?;
        set_color_filter(paint,filter);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original same nullable ColorFilter field read.
/// # Safety
/// Paint is live/serialized; output is exclusive uninitialized storage.
// API: M:android.graphics.Paint#getColorFilter()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_get_color_filter(paint:*const c_void,output:*mut Reference)->bool{
    if let Some(filter)=color_filter(paint){output.write(crate::native_graphics_color_filter::sdk::reference(&filter));true}
    else{false}
}
/// Original native anti-alias setter.
/// # Safety
/// Same exclusively borrowed allocating Paint object.
// API: M:android.graphics.Paint#setAntiAlias(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_anti_alias(paint:*mut c_void,enabled:bool){
    native_hwui_paint_set_anti_alias(lock_paint(paint).native.0.as_ptr(),enabled);
}
/// Original native filter-bitmap setter.
/// # Safety
/// Same exclusively borrowed allocating Paint object.
// API: M:android.graphics.Paint#setFilterBitmap(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_filter_bitmap(paint:*mut c_void,enabled:bool){
    native_hwui_paint_set_filter_bitmap(lock_paint(paint).native.0.as_ptr(),enabled);
}

/// Original Paint.set over the same native allocations, then its class fields.
/// # Safety
/// Both are live serialized Paint SDK handles. Distinct destination is exclusively
/// borrowed; source remains rooted through native copy and every retired field.
pub unsafe fn assign(destination: *mut c_void, source: *const c_void) {
    if destination.cast_const() == source { return; }
    let (mut destination, source) = if destination.addr() < source.addr() {
        (lock_paint(destination), lock_paint(source))
    } else {
        let source_guard = lock_paint(source);
        (lock_paint(destination), source_guard)
    };
    native_hwui_paint_assign(destination.native.0.as_ptr(), source.native.0.as_ptr());
    destination._color = source._color;
    destination.color_filter = source.color_filter.clone();
    destination.mask_filter = source.mask_filter.clone();
    destination.shader = source.shader.clone();
    destination.native_shader = source.native_shader;
    destination._has_path_effect = source._has_path_effect;
    destination.typeface = source.typeface.clone();
    destination.xfermode = source.xfermode.clone();
    destination._has_compat_scaling = source._has_compat_scaling;
    destination._compat_scaling = source._compat_scaling;
    destination._inverse_compat_scaling = source._inverse_compat_scaling;
    destination.locales = source.locales.clone();
    destination.bidi_flags = source.bidi_flags;
    destination.font_features = source.font_features.clone();
    destination.font_variations = source.font_variations.clone();
    destination.shadow = source.shadow;
    // Original setClassVariablesFrom does not copy mNativeColorFilter.
}

/// Original FontMetricsInt top/ascent/descent/bottom/leading fields.
#[derive(Clone, Copy, Default)]
pub struct FontMetricsInt {
    /// Maximum ascent, floor-rounded by the mature JNI helper.
    pub top: i32,
    /// Recommended ascent, SkScalarRoundToInt-rounded.
    pub ascent: i32,
    /// Recommended descent, SkScalarRoundToInt-rounded.
    pub descent: i32,
    /// Maximum descent, ceil-rounded.
    pub bottom: i32,
    /// Recommended extra line spacing.
    pub leading: i32,
}
/// Same original mutable FontMetricsInt object, including Builder's final
/// mFontMetricsInt passed to each LineHeightSpan callback. No copied values
/// are committed after a virtual callback which may have reentered the owner.
enum MetricsFields {
    Shared(Arc<Mutex<FontMetricsInt>>),
    Inherited(Arc<dyn InheritedMetricsFields>),
}
trait InheritedMetricsFields: Send + Sync {
    unsafe fn with_fields(&self, operation: &mut dyn FnMut(&mut FontMetricsInt));
}
struct InheritedMetrics<T> {
    whole: Arc<Mutex<T>>,
    field: fn(&mut T) -> &mut FontMetricsInt,
}
impl<T: Send + 'static> InheritedMetricsFields for InheritedMetrics<T> {
    unsafe fn with_fields(&self, operation: &mut dyn FnMut(&mut FontMetricsInt)) {
        let mut whole = self.whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        operation((self.field)(&mut whole));
    }
}
/// Same original FontMetricsInt fields, including fields inherited by
/// BoringLayout.Metrics. An inherited reference roots that SAME whole object;
/// it neither creates a second FontMetricsInt nor copies values around calls.
pub struct FontMetricsIntReference {
    fields: MetricsFields,
}
impl Clone for FontMetricsIntReference {
    fn clone(&self) -> Self {
        Self { fields: match &self.fields {
            MetricsFields::Shared(fields) => MetricsFields::Shared(fields.clone()),
            MetricsFields::Inherited(fields) => MetricsFields::Inherited(fields.clone()),
        } }
    }
}
impl FontMetricsIntReference {
    /// Projects the same original fields allocation; creates no metrics object.
    pub fn from_shared(fields: Arc<Mutex<FontMetricsInt>>) -> Self {
        Self { fields: MetricsFields::Shared(fields) }
    }
    /// Borrows an inherited FontMetricsInt field of the SAME actual whole
    /// object's allocation. Only this Rust language reference is allocated.
    /// # Safety
    /// The field function returns that object's actual FontMetricsInt field
    /// without callbacks, reentry, snapshot or substitution. The original
    /// whole component/image remains live through every use and final drop.
    pub unsafe fn from_inherited<T: Send + 'static>(whole: Arc<Mutex<T>>,
        field: fn(&mut T) -> &mut FontMetricsInt) -> Self {
        Self { fields: MetricsFields::Inherited(Arc::new(InheritedMetrics { whole, field })) }
    }
    /// Executes a short original fields read or mutation. Every guard retires
    /// here before another virtual callback can observe or mutate this object.
    ///
    /// # Safety
    /// The closure does not call virtual span/text/Layout/APP code or reenter
    /// these fields. It must not retain references beyond its return.
    pub unsafe fn with_fields<R>(&self, operation: impl FnOnce(&mut FontMetricsInt) -> R) -> R {
        match &self.fields {
            MetricsFields::Shared(fields) => {
                let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                operation(&mut fields)
            }
            MetricsFields::Inherited(fields) => {
                let mut operation = Some(operation);
                let mut result = None;
                // This private field projection invokes its short accessor
                // exactly once; no Android virtual callback is introduced.
                unsafe { fields.with_fields(&mut |fields| {
                    result = Some(operation.take().expect("single inherited fields access")(fields));
                }) };
                result.expect("inherited fields accessor returns once")
            }
        }
    }
}
/// Same mature PaintGlue getMetricsInternal / optional doFontExtent results.
/// # Safety
/// Live, exclusively serialized original Paint handle; UTF16 survives return.
/// `text` is None for the base-font query, Some for the whole LTR fallback run.
pub unsafe fn font_metrics_int(paint: *mut c_void, text: Option<&[u16]>) -> FontMetricsInt {
    let paint = lock_paint(paint);
    let mut fields = [0; 5];
    native_hwui_paint_font_metrics(paint.native.0.as_ptr(), text.map_or(std::ptr::null(), |text| text.as_ptr()),
        text.map_or(0, <[u16]>::len), text.is_some(), fields.as_mut_ptr());
    FontMetricsInt { top: fields[0], ascent: fields[1], descent: fields[2], bottom: fields[3], leading: fields[4] }
}
/// Original whole-run getRunCharacterAdvance with no requested advances array.
/// # Safety
/// Same serialized Paint and full LTR text/context; no pointer escapes the call.
pub unsafe fn full_run_advance(paint: *const c_void, text: &[u16]) -> f32 {
    if text.is_empty() { return 0.0; }
    let paint = lock_paint(paint);
    native_hwui_paint_full_run_advance(paint.native.0.as_ptr(), text.as_ptr(), text.len())
}
/// Original class mBidiFlags, copied by Paint.set, not inferred from text direction.
/// # Safety
/// Same serialized original Paint handle through the synchronous read.
pub unsafe fn bidi_flags(paint: *const c_void) -> i32 { lock_paint(paint).bidi_flags }
/// Original start/end hyphen edits on the same mature Paint allocation.
/// # Safety
/// Same exclusively serialized original Paint handle.
pub unsafe fn set_hyphen_edits(paint: *mut c_void, start: u32, end: u32) {
    native_hwui_paint_set_hyphen_edits(lock_paint(paint).native.0.as_ptr(), start, end);
}

impl Paint {
    /// Original constructor, shared directly with other Framework owners.
    pub fn new(flags: u32) -> Result<Self, CallbackFailure> {
        // SAFETY: The C++ owner transfers a newly allocated android::Paint.
        let native =
            NonNull::new(unsafe { native_hwui_paint_create(flags | HIDDEN_DEFAULT_FLAGS) })
                .expect("successful original nInit transfers one native Paint");
        let state = PaintState {
            native: NativePaint(native),
            typeface: None,
            locales: None,
            _compat_scaling: 1.0,
            _inverse_compat_scaling: 1.0,
            _has_compat_scaling: false,
            _color: 0,
            _has_path_effect: false,
            color_filter: None,
            mask_filter: None,
            xfermode: None,
            native_color_filter: 0,
            shader: None,
            native_shader: 0,
            bidi_flags: 2,
            font_features: None,
            font_variations: None,
            shadow: ShadowLayer::default(),
        };
        let mut paint = Self(Arc::new(Mutex::new(state)));
        let locales = LocaleList::default_list(true)?;
        // Original Paint(int) calls setTextLocales, including its real null/
        // empty IAE before any mLocales commit or Minikin cache lookup.
        unsafe { styles::set_text_locales(paint.as_native_handle(), locales)?; }
        lock_state(&paint.0)._color = 0xff00_0000_0000_0000;
        Ok(paint)
    }

    /// Original Paint copy constructor with an independent native peer and fields.
    pub fn copy_of(source: &Self) -> Result<Self, CallbackFailure> {
        copy_paint(&lock_state(&source.0))
    }

    /// The original live Paint receiver for owner calls. It borrows this Paint.
    pub fn as_native_handle(&mut self) -> *mut c_void {
        self.as_borrowed_native_handle().cast_mut()
    }

    /// The same original Paint receiver through a shared owner reference.
    pub fn as_borrowed_native_handle(&self) -> *const c_void {
        Arc::as_ptr(&self.0).cast()
    }

    /// Original color of this same Paint.
    pub fn color(&self) -> u32 { lock_state(&self.0).color() }

    /// Original alpha derived from the packed Android color.
    pub fn alpha(&self) -> i32 { unsafe { alpha(self.as_borrowed_native_handle()) } }

    /// Original nullable BlendMode retained by this Paint.
    pub fn blend_mode(&self) -> Option<BlendMode> {
        lock_state(&self.0).blend_mode()
    }

    /// Original Paint.setAlpha, including the packed color update.
    pub fn set_alpha(&mut self, alpha: i32) -> Result<(), CallbackFailure> {
        lock_state(&self.0).set_alpha(alpha)
    }
    /// Same original anti-alias flag update, retaining every other Paint flag.
    pub fn set_anti_alias(&mut self, enabled: bool) {
        unsafe { native_hwui_paint_set_anti_alias(lock_state(&self.0).native.0.as_ptr(), enabled); }
    }
    /// Original sRGB color update, native first and mColor second.
    pub fn set_color(&mut self, color: u32) {
        lock_state(&self.0).set_color(color);
    }
    /// Original Paint.Style ordinal, with no allocation or caller-local state.
    pub fn set_style(&mut self, style: i32) {
        unsafe { styles::set_style(self.as_native_handle(), style); }
    }

    /// Original Paint.Style.STROKE.
    pub fn set_stroke_style(&mut self) { self.set_style(1); }

    /// Original native Paint stroke width.
    pub fn set_stroke_width(&mut self, width: f32) {
        unsafe { native_hwui_paint_set_stroke_width(lock_state(&self.0).native.0.as_ptr(), width); }
    }

    /// Original Paint path effect and whether the Android object is present.
    pub fn set_path_effect(&mut self, effect: Option<&crate::native_graphics_path_effect::PathEffect>) {
        let native = effect.map_or(std::ptr::null_mut(), crate::native_graphics_path_effect::PathEffect::as_native_ptr);
        lock_state(&self.0).set_path_effect(native, effect.is_some());
    }

    /// Original Paint dither flag.
    pub fn set_dither(&mut self, enabled: bool) {
        unsafe { native_hwui_paint_set_dither(lock_state(&self.0).native.0.as_ptr(), enabled); }
    }

    /// Original Paint shader object, retaining the same allocation.
    pub fn shader(&self) -> Option<Arc<crate::native_graphics_shader::Shader>> {
        lock_state(&self.0).shader.clone()
    }

    /// Replaces the same Paint's shader before its next native use.
    pub fn set_shader(&mut self, shader: Option<Arc<crate::native_graphics_shader::Shader>>) {
        unsafe { set_shader(self.as_native_handle(), shader); }
    }

    /// Original Paint filter object, retaining the same allocation.
    pub fn color_filter(&self) -> Option<crate::native_graphics_color_filter::ColorFilter> {
        lock_state(&self.0).color_filter.clone()
    }

    /// Replaces the original filter and invalidates lazy native realization.
    pub fn set_color_filter(&mut self, filter: Option<crate::native_graphics_color_filter::ColorFilter>) {
        unsafe { set_color_filter(self.as_native_handle(), filter); }
    }

    /// Original Paint bitmap filtering flag.
    pub fn set_filter_bitmap(&mut self, enabled: bool) {
        unsafe { native_hwui_paint_set_filter_bitmap(lock_state(&self.0).native.0.as_ptr(), enabled); }
    }

    /// Original Paint text size in native pixels.
    pub fn text_size(&self) -> f32 {
        unsafe { native_hwui_paint_get_text_size(lock_state(&self.0).native.0.as_ptr()) }
    }

    /// Original Paint text size, with native validation.
    pub fn set_text_size(&mut self, size: f32) {
        unsafe { native_hwui_paint_set_text_size(lock_state(&self.0).native.0.as_ptr(), size); }
    }

    /// Original Paint fake-bold text flag.
    pub fn set_fake_bold_text(&mut self, bold: bool) {
        unsafe { native_hwui_paint_set_fake_bold_text(lock_state(&self.0).native.0.as_ptr(), bold); }
    }

    /// Original Paint text skew.
    pub fn set_text_skew_x(&mut self, skew: f32) {
        unsafe { native_hwui_paint_set_text_skew_x(lock_state(&self.0).native.0.as_ptr(), skew); }
    }

    /// Original Paint text horizontal scale.
    pub fn set_text_scale_x(&mut self, scale: f32) {
        unsafe { native_hwui_paint_set_text_scale_x(lock_state(&self.0).native.0.as_ptr(), scale); }
    }

    /// Same Typeface Java object for text code still using the Typeface capability.
    pub fn typeface(&self) -> Option<native_typeface_client::Typeface> {
        let face = lock_state(&self.0).typeface.clone()?;
        Some(unsafe { native_typeface_client::Typeface::from_owned_reference(
            crate::native_graphics_typeface::reference(face)) })
    }

    /// Original setTypeface, accepting the existing Typeface capability.
    pub fn set_typeface(&mut self, face: Option<&native_typeface_client::Typeface>)
        -> Result<Option<native_typeface_client::Typeface>, CallbackFailure> {
        let reference = face.map_or(std::ptr::null(), |face| face.as_reference());
        let value = unsafe { crate::native_graphics_typeface::from_reference(reference) }?;
        lock_state(&self.0).set_typeface(value);
        Ok(face.cloned())
    }
    /// Original nullable BlendMode argument retains that enum's SAME Xfermode.
    pub fn set_blend_mode(&mut self, mode: Option<BlendMode>) {
        unsafe { effects::set_xfermode(self.as_native_handle(), mode.map(BlendMode::xfermode)); }
    }
}

/// Original Paint.getTypeface retains this same nullable object, without resolving a default.
/// # Safety
/// Paint is a live shared API borrow; output is writable and read only when present.
// API: M:android.graphics.Paint#getTypeface()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_get_typeface(paint: *const c_void,
    output: *mut Reference) -> bool {
    let paint = lock_paint(paint);
    match paint.typeface.as_ref() {
        Some(face) => { output.write(crate::native_graphics_typeface::reference(face.clone())); true }
        None => false,
    }
}

/// Original Paint.setTypeface: evaluate native_instance, mutate HWUI, then commit mTypeface.
/// # Safety
/// Paint is exclusively borrowed; a present Typeface is a live resident API reference.
// API: M:android.graphics.Paint#setTypeface(android.graphics.Typeface)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_typeface(paint: *mut c_void,
    face: *const Reference) -> *mut c_void {
    let face = match crate::native_graphics_typeface::from_reference(face) {
        Ok(face) => face,
        Err(failure) => return failure.into_owned_handle(),
    };
    lock_paint(paint).set_typeface(face);
    std::ptr::null_mut()
}

/// Original hidden Paint.setCompatibilityScaling, used only inside the same Framework.
/// The flag and reciprocal are the original Paint fields, not a TextPaint policy copy.
/// # Safety
/// `paint` is the live unique Paint API handle, exclusively borrowed for this call.
/// Its SDK lease must outlive the call; no foreign allocation layout is accepted.
pub unsafe fn set_compatibility_scaling(paint: *mut c_void, factor: f32) {
    let mut paint = lock_paint(paint);
    if factor == 1.0 {
        paint._has_compat_scaling = false;
        paint._compat_scaling = 1.0;
        paint._inverse_compat_scaling = 1.0;
    } else {
        paint._has_compat_scaling = true;
        paint._compat_scaling = factor;
        paint._inverse_compat_scaling = 1.0 / factor;
    }
}

/// Original Paint.getTextSize from this same HWUI Paint's SkFont.
/// # Safety
/// `paint` is a retained Paint API handle without simultaneous mutation.
// API: M:android.graphics.Paint#getTextSize()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_get_text_size(paint: *const c_void) -> f32 {
    native_hwui_paint_get_text_size(lock_paint(paint).native.0.as_ptr())
}

/// Original Paint.setTextSize; its existing HWUI receiver ignores negative values and NaN.
/// # Safety
/// `paint` is a live exclusive Paint API handle.
// API: M:android.graphics.Paint#setTextSize(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_text_size(paint: *mut c_void, size: f32) {
    native_hwui_paint_set_text_size(lock_paint(paint).native.0.as_ptr(), size);
}

/// Original Paint.setFakeBoldText on the same native SkFont.
/// # Safety
/// `paint` is a live exclusive Paint API handle.
// API: M:android.graphics.Paint#setFakeBoldText(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_fake_bold_text(paint: *mut c_void, bold: bool) {
    native_hwui_paint_set_fake_bold_text(lock_paint(paint).native.0.as_ptr(), bold);
}

/// Original Paint.setTextSkewX, passing the original float to SkFont without sanitization.
/// # Safety
/// `paint` is a live exclusive Paint API handle.
// API: M:android.graphics.Paint#setTextSkewX(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_text_skew_x(paint: *mut c_void, skew: f32) {
    native_hwui_paint_set_text_skew_x(lock_paint(paint).native.0.as_ptr(), skew);
}

/// Original Paint.setTextScaleX on its same native SkFont.
/// # Safety
/// `paint` is a live exclusive Paint API handle.
// API: M:android.graphics.Paint#setTextScaleX(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_text_scale_x(paint: *mut c_void, scale: f32) {
    native_hwui_paint_set_text_scale_x(lock_paint(paint).native.0.as_ptr(), scale);
}

/// Constructs Paint with explicit flags and one same-object ownership capability.
///
/// # Safety
/// output is writable and read only after null-success. Failure transfers one
/// original CallbackFailure retention; no partially constructed Paint escapes.
// API: C:android.graphics.Paint#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_create(
    flags: u32,
    output: *mut PaintApiReference,
) -> *mut c_void {
    match Paint::new(flags) {
        Ok(paint) => {
            output.write(ownership::reference(paint));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Sets the sRGB color in both the original native Paint and the packed framework value.
///
/// # Safety
/// Paint must be a live exclusive handle returned by create, with no concurrent access.
// API: M:android.graphics.Paint#setColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_color(paint: *mut c_void, color: u32) {
    lock_paint(paint).set_color(color);
}

/// Original Paint.getColor, reading the framework mColor rather than a rendered HWUI color.
/// The reached int setter and constructor pack sRGB in its high 32 bits, so this is precisely
/// Color.toArgb's original sRGB branch. No ColorLong setter/other color space is admitted here.
/// # Safety
/// Paint is a retained owner allocation, synchronously borrowed without concurrent mutation.
// API: M:android.graphics.Paint#getColor()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_get_color(paint: *const c_void) -> u32 {
    lock_paint(paint).color()
}

/// Sets original native Paint style.
///
/// # Safety
/// Paint must be live and exclusively borrowed for this call.
// API: M:android.graphics.Paint#setStyle(android.graphics.Paint.Style)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_style(paint: *mut c_void, style: i32) {
    styles::set_style(paint, style);
}

/// Sets stroke width with original SkPaint range handling.
///
/// # Safety
/// Paint must be live and exclusively borrowed for this call.
// API: M:android.graphics.Paint#setStrokeWidth(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_stroke_width(paint: *mut c_void, width: f32) {
    native_hwui_paint_set_stroke_width(lock_paint(paint).native.0.as_ptr(), width);
}

/// # Safety
/// The original Paint API receiver is retained and exclusively borrowed.
// API: M:android.graphics.Paint#setStrokeJoin(android.graphics.Paint.Join)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_stroke_join(paint: *mut c_void, join: i32) {
    native_hwui_paint_set_stroke_join(lock_paint(paint).native.0.as_ptr(), join);
}

/// # Safety
/// The original Paint API receiver is retained and exclusively borrowed.
// API: M:android.graphics.Paint#setStrokeMiter(float)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_set_stroke_miter(paint: *mut c_void, miter: f32) {
    native_hwui_paint_set_stroke_miter(lock_paint(paint).native.0.as_ptr(), miter);
}

static MASK_FILTER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static XFERMODE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
