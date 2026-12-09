// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Canvas/BaseCanvas object fields over the same mature HWUI peer.
//! Rust preserves Java validation/state; all geometry and rendering stay in HWUI.

#[cfg(not(native_framework_libcore))]
extern crate self as native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_font;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_shader;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_matrix_client::Matrix;
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{Arc, Mutex, Weak},
};
mod base_canvas;
mod drawing;
pub mod text;
pub use text::CanvasPrecomputedText;
pub use drawing::BaseCanvas;
pub use base_canvas::{CanvasBitmap, CanvasNinePatch, CanvasSubclass, CanvasTextureLayer, CanvasRenderNode,
    CanvasMesh, CanvasMeasuredText,
    throw_if_cannot_draw as validate_bitmap_pixels};
#[cfg(not(native_framework_libcore))]
pub use base_canvas::CanvasBitmapPeer;
pub use crate::native_graphics_shader::RuntimeShaderBuilder as CanvasRuntimeShader;
pub mod compatibility;
mod state;
/// Original legacy Canvas.MATRIX_SAVE_FLAG.
pub const MATRIX_SAVE_FLAG:i32=0x01;
/// Original legacy Canvas.CLIP_SAVE_FLAG.
pub const CLIP_SAVE_FLAG:i32=0x02;
/// Original legacy Canvas.HAS_ALPHA_LAYER_SAVE_FLAG.
pub const HAS_ALPHA_LAYER_SAVE_FLAG:i32=0x04;
/// Original legacy Canvas.FULL_COLOR_LAYER_SAVE_FLAG.
pub const FULL_COLOR_LAYER_SAVE_FLAG:i32=0x08;
/// Original legacy Canvas.CLIP_TO_LAYER_SAVE_FLAG.
pub const CLIP_TO_LAYER_SAVE_FLAG:i32=0x10;
/// Original Canvas.ALL_SAVE_FLAG.
pub const ALL_SAVE_FLAG:i32=0x1f;
/// Original vertex mode value family, not a new rendering algorithm.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum VertexMode{
    /// Independent triangles.
    Triangles=0,
    /// Triangle strip.
    TriangleStrip=1,
    /// Triangle fan.
    TriangleFan=2,
}
/// Original deprecated conservative EdgeType values; quickReject ignores it.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum EdgeType{
    /// Original black/white edge value.
    Bw=0,
    /// Original anti-aliased edge value.
    Aa=1,
}

struct NativeCanvas(NonNull<c_void>);
// Serialized original Canvas calls are required. The Rust lock protects native
// lifetime access; it does not add a thread/Looper or execute foreign callbacks.
unsafe impl Send for NativeCanvas {}
impl Drop for NativeCanvas {
    fn drop(&mut self) {
        unsafe {
            native_graphics_canvas_delete(self.0.as_ptr());
        }
    }
}
struct NativeFilter(*mut c_void);
unsafe impl Send for NativeFilter {}
unsafe impl Sync for NativeFilter {}
impl Drop for NativeFilter {
    fn drop(&mut self) {
        unsafe {
            native_graphics_paint_flags_filter_release(self.0);
        }
    }
}
/// The original DrawFilter/PaintFlagsDrawFilter allocation. A zero native handle
/// is valid when clearBits|setBits is zero; it is not a missing Java object.
pub struct DrawFilter {
    native: NativeFilter,
}
impl DrawFilter {
    /// Original filter's same native pointer, with zero legal for an empty mask.
    /// # Safety
    /// The original allocating DrawFilter remains alive through native use.
    pub unsafe fn native_handle(&self) -> *mut c_void { self.native.0 }
    /// Original PaintFlagsDrawFilter ctor delegates unchanged flags to HWUI.
    pub fn new_paint_flags(clear_bits: i32, set_bits: i32) -> Arc<Self> {
        Arc::new(Self {
            native: NativeFilter(unsafe {
                native_graphics_paint_flags_filter_create(clear_bits, set_bits)
            }),
        })
    }
}
/// Original Canvas superclass zero density/null fields plus the empty raster
/// peer. Native destructor replaces only GC/NativeAllocationRegistry cleanup.
pub struct Canvas {
    self_reference: Weak<Canvas>,
    // Native peer goes first so its internal sk_sp is retired before the last
    // original mDrawFilter object field. Both remain in the same HWUI owner.
    native: Mutex<Option<NativeCanvas>>,
    filter: Mutex<Option<Arc<DrawFilter>>>,
    bitmap: Mutex<Option<CanvasBitmap>>,
    density: std::sync::atomic::AtomicI32,
    screen_density: std::sync::atomic::AtomicI32,
    allow_hardware_features_in_software: std::sync::atomic::AtomicBool,
    // Original subtype override binding is resident. It may point weakly to
    // the enclosing Picture/Surface, while outward leases retain that owner.
    subclass: Option<Arc<dyn CanvasSubclass>>,
}
impl Canvas {
    /// Original software Canvas.drawRenderNode rejects before dereferencing node.
    pub fn draw_render_node(&self,_node:Option<&dyn CanvasRenderNode>)->Result<(),CallbackFailure>{
        Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Software rendering doesn't support drawRenderNode".to_utf16_vec())))
    }
    /// Original shared SkGraphics font-cache purge, not a Canvas-local cache.
    pub fn free_caches() { unsafe { native_graphics_canvas_free_caches(); } }
    /// Original shared Minikin layout-cache purge.
    pub fn free_text_layout_caches() { unsafe { native_graphics_canvas_free_text_layout_caches(); } }
    /// Actual Canvas(), isHardwareAccelerated=false, nInitRaster(0), same native
    /// destructor registration. No alternate Skia engine or second cache exists.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Self::new_raster(None)
    }
    fn new_raster(subclass: Option<Arc<dyn CanvasSubclass>>) -> Result<Arc<Self>, CallbackFailure> {
        let raw = unsafe { native_graphics_canvas_create_raster() };
        let raw = NonNull::new(raw).expect("original Canvas::create_canvas new raster allocation");
        Ok(Arc::new_cyclic(|self_reference| Self {
            self_reference: self_reference.clone(),
            native: Mutex::new(Some(NativeCanvas(raw))),
            filter: Mutex::new(None),
            bitmap: Mutex::new(None),
            density: std::sync::atomic::AtomicI32::new(0),
            screen_density: std::sync::atomic::AtomicI32::new(0),
            allow_hardware_features_in_software: std::sync::atomic::AtomicBool::new(false),
            subclass,
        }))
    }
    /// Original nativeFilter read -> mDrawFilter assignment -> nSetDrawFilter.
    /// Rust and HWUI each retain their original reference to the SAME filter.
    /// # Safety
    /// All calls on this original Canvas follow the same serialized caller contract.
    pub unsafe fn set_draw_filter(&self, filter: Option<Arc<DrawFilter>>) {
        let raw = filter
            .as_ref()
            .map_or(std::ptr::null_mut(), |filter| filter.native.0);
        let retired = std::mem::replace(
            &mut *self
                .filter
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            filter,
        );
        {
            let canvas = self
                .native
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            native_graphics_canvas_set_filter(canvas.as_ref().map_or(std::ptr::null_mut(),
                |canvas| canvas.0.as_ptr()), raw);
        }
        drop(retired);
    }
}
extern "C" {
    // ABI-INTEROP: CanvasJNI::freeCaches
    fn native_graphics_canvas_free_caches();
    // ABI-INTEROP: CanvasJNI::freeTextLayoutCaches
    fn native_graphics_canvas_free_text_layout_caches();
    // ABI-INTEROP: CanvasJNI::initRaster
    fn native_graphics_canvas_create_raster() -> *mut c_void;
    // ABI-INTEROP: CanvasJNI::delete_canvas
    fn native_graphics_canvas_delete(canvas: *mut c_void);
    // ABI-INTEROP: CanvasJNI::setPaintFilter
    fn native_graphics_canvas_set_filter(canvas: *mut c_void, filter: *mut c_void);
    // ABI-INTEROP: PaintFilterGlue::CreatePaintFlagsFilter
    fn native_graphics_paint_flags_filter_create(clear_bits: i32, set_bits: i32) -> *mut c_void;
    // ABI-INTEROP: PaintFilterGlue::finalizer
    fn native_graphics_paint_flags_filter_release(filter: *mut c_void);
}
/// Android API projection remains in Frame; APPs never link this owner crate.
pub mod sdk_owner;
#[cfg(native_framework_libcore)]
mod bitmap_sdk;
