// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless public Canvas/DrawFilter SDK, calling their original Frame owners.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void, mem::MaybeUninit};
/// The same original DrawFilter allocation, including a valid zero native peer.
#[derive(Clone)]
pub struct DrawFilter(Reference);
/// Original PaintFlagsDrawFilter public ctor object, not an APP-side flags cache.
pub struct PaintFlagsDrawFilter(DrawFilter);
impl PaintFlagsDrawFilter {
    /// Calls the original ctor with full signed int flags, without APP masking.
    pub fn new(clear_bits: i32, set_bits: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe {
            native_paint_flags_draw_filter_sdk_new(clear_bits, set_bits, output.as_mut_ptr())
        };
        if failure.is_null() {
            Ok(Self(DrawFilter(unsafe { output.assume_init() })))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original same object viewed as its DrawFilter API receiver.
    pub fn as_draw_filter(&self) -> &DrawFilter {
        &self.0
    }
}
/// The original Canvas on the current drawing thread. Callback loans cannot
/// be retained as another Canvas or sent to a worker.
#[repr(transparent)]
pub struct Canvas(native_canvas_sdk_abi::Canvas);

/// An ordinary raster Canvas reused by a serialized graphics owner.
pub struct RasterCanvas {
    object: SharedReference,
    operations: &'static native_canvas_sdk_abi::Operations,
    monitor: Monitor,
}

impl RasterCanvas {
    /// Creates the original empty raster Canvas for reuse across workers.
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self::from_raster(Canvas::new()?))
    }

    /// Creates the original bitmap-backed raster Canvas for serialized reuse.
    pub fn with_bitmap(bitmap: Option<&native_bitmap_client::Bitmap>) -> Result<Self, CallbackFailure> {
        Ok(Self::from_raster(Canvas::with_bitmap(bitmap)?))
    }

    fn from_raster(canvas: Canvas) -> Self {
        let (object, operations) = canvas.0.into_parts();
        // Only the plain raster constructors enter here. Their owner uses an
        // Arc with synchronized fields and no Picture or Surface thread loan.
        let object = unsafe { SharedReference::from_owned(object) };
        Self { object, operations, monitor: Monitor::new() }
    }

    /// Borrows the same Canvas for the full operation. Reentrant calls by the
    /// current caller use the same native object under the same monitor.
    pub fn with_canvas<T>(&self, draw: impl FnOnce(&Canvas) -> T) -> T {
        let _guard = self.monitor.enter();
        let object = self.object.clone().into_reference();
        let canvas = Canvas(unsafe { native_canvas_sdk_abi::Canvas::from_owner_parts(object, self.operations) });
        draw(&canvas)
    }
}
impl Canvas {
    /// Original Canvas.saveLayer with null bounds/paint and the public default flags.
    pub fn save_empty_layer(&self) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_canvas_sdk_save_empty_layer(canvas: *const Reference, result: *mut i32) -> *mut c_void;
        }
        let mut result = 0;
        unsafe { completed(native_canvas_sdk_save_empty_layer(self.0.as_reference(), &mut result))?; }
        Ok(result)
    }

    /// Original floating-point clipRect, preserving subpixel clipping.
    pub fn clip_rect_f32(&self, bounds: [f32; 4]) -> Result<bool, CallbackFailure> {
        unsafe {
            extern "C" {
                fn native_canvas_sdk_clip_rect_f32(canvas: *const Reference,
                    bounds: *const [f32; 4], result: *mut bool) -> *mut c_void;
            }
            let mut result = false;
            completed(native_canvas_sdk_clip_rect_f32(self.0.as_reference(), &bounds, &mut result))?;
            Ok(result)
        }
    }

    /// Original clipPath or clipOutPath over the same original Path allocation.
    pub fn clip_path(&self, path: &native_graphics_path_sdk::Path, difference: bool)
        -> Result<bool, CallbackFailure> {
        unsafe {
            extern "C" {
                fn native_canvas_sdk_clip_path(canvas: *const Reference, path: *const Reference,
                    difference: bool, result: *mut bool) -> *mut c_void;
            }
            let mut result = false;
            completed(native_canvas_sdk_clip_path(self.0.as_reference(), path.as_reference(), difference, &mut result))?;
            Ok(result)
        }
    }
    /// Original final pivot scale on this same Canvas save/matrix state.
    pub fn scale_pivot(&self,x:f32,y:f32,px:f32,py:f32)->Result<(),CallbackFailure>{
        unsafe {
            extern "C"{fn native_canvas_sdk_scale_pivot(canvas:*const Reference,
                x:f32,y:f32,px:f32,py:f32)->*mut c_void;}
            completed(native_canvas_sdk_scale_pivot(self.0.as_reference(),x,y,px,py))
        }
    }
    /// Original setBitmap, retaining its same mutable Bitmap and subtype checks.
    pub fn set_bitmap(&self,bitmap:Option<&native_bitmap_client::Bitmap>)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_set_bitmap(canvas:*const Reference,bitmap:*const Reference)->*mut c_void;}
        let bitmap = bitmap.map_or(std::ptr::null(), |bitmap| bitmap.as_reference());
        unsafe { completed(native_canvas_sdk_set_bitmap(self.0.as_reference(), bitmap)) }
    }
    /// Original Path draw with the same shared Path geometry.
    pub fn draw_path(&self,path:Option<&native_graphics_path_sdk::Path>,
        paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_draw_path(canvas:*const Reference,path:*const Reference,
            paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_path(self.0.as_reference(),path.map_or(std::ptr::null(),|path|path.as_reference()),
            paint.map_or(std::ptr::null(),|paint|paint.as_borrowed_native_handle()))) }
    }
    /// Original RectF rounded rectangle, with nullable RectF/Paint checks in Frame.
    pub fn draw_round_rect(&self,bounds:Option<[f32;4]>,rx:f32,ry:f32,
        paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_draw_round_rect(canvas:*const Reference,bounds:*const[f32;4],
            rx:f32,ry:f32,paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_round_rect(self.0.as_reference(),bounds.as_ref().map_or(std::ptr::null(),|r|r),
            rx,ry,paint.map_or(std::ptr::null(),|paint|paint.as_borrowed_native_handle()))) }
    }
    /// Original circle on this same raster/recording object.
    pub fn draw_circle(&self,x:f32,y:f32,radius:f32,paint:Option<&native_graphics_paint_client::Paint>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_draw_circle(canvas:*const Reference,x:f32,y:f32,radius:f32,
            paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_circle(self.0.as_reference(),x,y,radius,
            paint.map_or(std::ptr::null(),|paint|paint.as_borrowed_native_handle()))) }
    }
    /// Original position Bitmap overload, retaining original density behavior.
    pub fn draw_bitmap(&self,bitmap:Option<&native_bitmap_client::Bitmap>,x:f32,y:f32,
        paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_draw_bitmap(canvas:*const Reference,bitmap:*const Reference,
            x:f32,y:f32,paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_bitmap(self.0.as_reference(),bitmap.map_or(std::ptr::null(),|b|b.as_reference()),
            x,y,paint.map_or(std::ptr::null(),|p|p.as_borrowed_native_handle()))) }
    }
    /// Original drawBitmap(Bitmap, Matrix, Paint) overload.
    pub fn draw_bitmap_matrix(&self,bitmap:Option<&native_bitmap_client::Bitmap>,
        matrix:&native_graphics_matrix_sdk::Matrix,
        paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_draw_bitmap_matrix(canvas:*const Reference,bitmap:*const Reference,
            matrix:*const Reference,paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_bitmap_matrix(self.0.as_reference(),bitmap.map_or(std::ptr::null(),|b|b.as_reference()),
            matrix.as_reference(),paint.map_or(std::ptr::null(),|p|p.as_borrowed_native_handle()))) }
    }
    /// Original integer clipRect INTERSECT on the same raster/recording Canvas.
    pub fn clip_rect(&self,left:i32,top:i32,right:i32,bottom:i32)->Result<bool,CallbackFailure>{
        unsafe {
            extern "C"{fn native_canvas_sdk_clip_rect(canvas:*const Reference,
                left:i32,top:i32,right:i32,bottom:i32,output:*mut bool)->*mut c_void;}
            let mut output=false;
            completed(native_canvas_sdk_clip_rect(self.0.as_reference(),left,top,right,bottom,&mut output))?;
            Ok(output)
        }
    }
    /// Original Rect-returning convenience overload's real clip fields.
    pub fn clip_bounds(&self)->Result<[i32;4],CallbackFailure>{
        unsafe {
            extern "C"{fn native_canvas_sdk_get_clip_bounds(canvas:*const Reference,bounds:*mut[i32;4],
                nonempty:*mut bool)->*mut c_void;}
            let mut bounds=[0;4];let mut nonempty=false;
            completed(native_canvas_sdk_get_clip_bounds(self.0.as_reference(),&mut bounds,&mut nonempty))?;
            Ok(bounds)
        }
    }
    /// Original restore on the same save stack, with its owner compatibility checks.
    pub fn restore(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_canvas_sdk_restore(canvas:*const Reference)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_restore(self.0.as_reference())) }
    }
    /// Original drawRect with the same SDK Paint allocation and its lazy Shader.
    pub fn draw_rect(&self,bounds:[f32;4],paint:Option<&native_graphics_paint_client::Paint>)
        ->Result<(),CallbackFailure> {
        extern "C" {fn native_canvas_sdk_draw_rect(canvas:*const Reference,l:f32,t:f32,r:f32,b:f32,
            paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_rect(self.0.as_reference(),bounds[0],bounds[1],bounds[2],bounds[3],
            paint.map_or(std::ptr::null(),|paint|paint.as_borrowed_native_handle()))) }
    }
    /// Draws the original UTF-16 string using the same Paint.
    pub fn draw_string(&self, text: &[u16], x: f32, y: f32,
        paint: &native_graphics_paint_client::Paint) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_canvas_sdk_draw_string(canvas: *const Reference, text: *const u16,
                length: usize, x: f32, y: f32, paint: *const c_void) -> *mut c_void;
        }
        unsafe { completed(native_canvas_sdk_draw_string(self.0.as_reference(), text.as_ptr(), text.len(),
            x, y, paint.as_borrowed_native_handle())) }
    }
    /// Original width of the active raster or recording Canvas.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        unsafe {
            extern "C" {
                fn native_canvas_sdk_width(canvas: *const Reference, output: *mut i32) -> *mut c_void;
            }
            let mut width = 0;
            completed(native_canvas_sdk_width(self.0.as_reference(), &mut width))?;
            Ok(width)
        }
    }
    /// Draws the same Paint over the original Canvas clip.
    pub fn draw_paint(&self, paint: &native_graphics_paint_client::Paint)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_canvas_sdk_draw_paint(canvas: *const Reference, paint: *const c_void) -> *mut c_void;
        }
        unsafe { completed(native_canvas_sdk_draw_paint(self.0.as_reference(), paint.as_borrowed_native_handle())) }
    }
    /// Original Rect/RectF overload, preserving all nullable arguments and checks.
    pub fn draw_bitmap_rect(&self,bitmap:Option<&native_bitmap_client::Bitmap>,
        source:Option<[f32;4]>,destination:Option<[f32;4]>,paint:Option<&native_graphics_paint_client::Paint>)
        ->Result<(),CallbackFailure> {
        extern "C" {fn native_canvas_sdk_draw_bitmap_rect(canvas:*const Reference,bitmap:*const Reference,
            source:*const [f32;4],destination:*const [f32;4],paint:*const c_void)->*mut c_void;}
        unsafe { completed(native_canvas_sdk_draw_bitmap_rect(self.0.as_reference(),
            bitmap.map_or(std::ptr::null(),|bitmap|bitmap.as_reference()),
            source.as_ref().map_or(std::ptr::null(),|source|source),
            destination.as_ref().map_or(std::ptr::null(),|destination|destination),
            paint.map_or(std::ptr::null(),|paint|paint.as_borrowed_native_handle()))) }
    }
    /// Original bitmap-backed Canvas constructor, preserving nullable Bitmap.
    /// Bitmap fields/peer stay in the same shared allocating owner.
    pub fn with_bitmap(bitmap:Option<&native_bitmap_client::Bitmap>)->Result<Self,CallbackFailure> {
        extern "C" {
            fn native_canvas_sdk_new_bitmap(bitmap:*const Reference,
                output:*mut native_canvas_sdk_abi::Canvas)->*mut c_void;
        }
        let mut output=MaybeUninit::uninit();
        unsafe { completed(native_canvas_sdk_new_bitmap(bitmap.map_or(std::ptr::null(),
            |bitmap|bitmap.as_reference()),output.as_mut_ptr()))?; }
        Ok(unsafe { Self::from_owned_api(output.assume_init()) })
    }
    /// Actual public empty constructor, not a fake token or no-op drawing state.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_canvas_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { Self::from_owned_api(output.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original nullable setDrawFilter; field assignment precedes HWUI setter.
    pub fn set_draw_filter(
        &self,
        filter: Option<&DrawFilter>,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = (self.0.operations().set_draw_filter)(
                self.0.as_reference(),
                filter.map_or(std::ptr::null(), |filter| &filter.0),
            );
            if failure.is_null() {
                Ok(())
            } else {
                Err(CallbackFailure::from_owned_handle(failure))
            }
        }
    }
    /// Original API object lease, preserving allocation identity and release.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
    /// Adopts the original issued Canvas, including an actual RecordingCanvas.
    pub fn from_owned_api(value: native_canvas_sdk_abi::Canvas) -> Self {
        Self(value)
    }

    /// Borrows the original Canvas through this synchronous draw callback.
    pub fn from_borrowed_api(value: &native_canvas_sdk_abi::Canvas) -> &Self {
        // Canvas is transparent over the owner-issued handle.
        unsafe { &*(value as *const native_canvas_sdk_abi::Canvas).cast::<Self>() }
    }
    /// Original Canvas.save on this same concrete object and stack.
    pub fn save(&self) -> Result<i32, CallbackFailure> {
        unsafe {
            let mut output = 0;
            completed((self.0.operations().save)(self.0.as_reference(), &mut output))?;
            Ok(output)
        }
    }
    /// Original compatibility and stack checks; this is not an SDK shadow stack.
    pub fn restore_to_count(&self, count: i32) -> Result<(), CallbackFailure> {
        unsafe { completed((self.0.operations().restore_to_count)(self.0.as_reference(), count)) }
    }
    /// Original current Canvas transformation.
    pub fn translate(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        unsafe {
            completed((self.0.operations().translate)(self.0.as_reference(), x, y))
        }
    }
    /// Original current Canvas scale.
    pub fn scale(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        unsafe {
            completed((self.0.operations().scale)(self.0.as_reference(), x, y))
        }
    }
    /// Original SRC_OVER drawColor on the actual raster/recording receiver.
    pub fn draw_color(&self, color: u32) -> Result<(), CallbackFailure> {
        unsafe { completed((self.0.operations().draw_color)(self.0.as_reference(), color)) }
    }
    /// Same concrete Canvas.isHardwareAccelerated, not a guessed renderer flag.
    pub fn is_hardware_accelerated(&self) -> Result<bool, CallbackFailure> {
        unsafe {
            let mut output = false;
            completed((self.0.operations().hardware)(self.0.as_reference(), &mut output))?;
            Ok(output)
        }
    }
}
unsafe fn completed(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}
extern "C" {
    fn native_canvas_sdk_new(output: *mut native_canvas_sdk_abi::Canvas) -> *mut c_void;
    fn native_paint_flags_draw_filter_sdk_new(
        clear_bits: i32,
        set_bits: i32,
        output: *mut Reference,
    ) -> *mut c_void;
}

impl Canvas {
    /// Original Canvas.rotate on the same Canvas save/matrix state.
    pub fn rotate(&self,degrees:f32)->Result<(),CallbackFailure>{
        unsafe {
            extern "C"{fn native_canvas_sdk_rotate(canvas:*const Reference,degrees:f32)->*mut c_void;}
            completed(native_canvas_sdk_rotate(self.0.as_reference(),degrees))
        }
    }
    /// Original pivot rotation with no APP-side transform state.
    pub fn rotate_pivot(&self,degrees:f32,x:f32,y:f32)->Result<(),CallbackFailure>{
        unsafe {
            extern "C"{fn native_canvas_sdk_rotate_pivot(canvas:*const Reference,degrees:f32,x:f32,y:f32)->*mut c_void;}
            completed(native_canvas_sdk_rotate_pivot(self.0.as_reference(),degrees,x,y))
        }
    }
}
