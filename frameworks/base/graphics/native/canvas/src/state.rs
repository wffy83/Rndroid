// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Canvas object state, stack/transform/clip/filter and finalizer operations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use std::sync::atomic::Ordering;

impl Canvas {
    /// Actual retained original Paint primitive used by Drawable's private Paint.
    /// Public BaseCanvas dispatch performs its original Shader checks separately.
    /// # Safety
    /// The same allocating Paint/source is retained through the mature call.
    pub unsafe fn draw_rect_with_native_paint(&self, l:f32,t:f32,r:f32,b:f32,paint:&crate::native_graphics_paint::NativePaintBorrow<'_>)
        -> Result<(), CallbackFailure> {
        if paint.as_ptr().is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        self.with_paint_pixels(paint, &mut || native_recording_canvas_draw_rect(self.native_handle(), l,t,r,b,paint.as_ptr()))
    }
    /// Original mature same-Paint text primitive for Layout/TextPaint.
    /// # Safety
    /// Original Paint and UTF-16 span remain rooted through synchronous drawing.
    pub unsafe fn draw_text_with_native_paint(&self, text:&[u16],x:f32,y:f32,bidi:i32,paint:&crate::native_graphics_paint::NativePaintBorrow<'_>)
        -> Result<(), CallbackFailure> {
        if paint.as_ptr().is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        self.with_paint_pixels(paint, &mut || {
            native_recording_canvas_draw_text(self.native_handle(),text.as_ptr(),text.len(),x,y,bidi,paint.as_ptr());
        })
    }
    /// Original Canvas(long) construction and NativeAllocationRegistry ownership.
    /// The default-density supplier is the existing Bitmap class query, evaluated
    /// only after the original zero-handle check, never a caller-supplied constant.
    /// # Safety
    /// A nonzero raw transfers exactly one original Canvas native-finalizer obligation.
    /// The resident subtype hook has no strong cycle; escaped subclass leases
    /// retain its actual enclosing original object through calls and final release.
    pub unsafe fn from_native_owned(raw: *mut c_void,
        default_density: impl FnOnce() -> i32, subclass: Option<Arc<dyn CanvasSubclass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let raw = NonNull::new(raw).ok_or_else(|| native_throwable_sdk::illegal_state_message(None))?;
        let native = NativeCanvas(raw);
        let density = default_density();
        Ok(Arc::new_cyclic(|self_reference| Self {
            self_reference: self_reference.clone(),
            native: Mutex::new(Some(native)), filter: Mutex::new(None),
            bitmap: Mutex::new(None), density: std::sync::atomic::AtomicI32::new(density),
            screen_density: std::sync::atomic::AtomicI32::new(0),
            allow_hardware_features_in_software: std::sync::atomic::AtomicBool::new(false),
            subclass,
        }))
    }
    /// Original CompatibleCanvas's empty superclass constructor plus resident override.
    pub fn new_with_subclass(subclass: Arc<dyn CanvasSubclass>) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_raster(Some(subclass))
    }
    /// Original protected BaseCanvas virtual check; PictureCanvas may record use.
    pub fn on_hw_feature_in_sw_mode(&self) -> Result<bool, CallbackFailure> {
        let default = !self.is_hw_features_in_sw_mode_enabled();
        match self.subclass.as_ref() {
            Some(subclass) => subclass.on_hw_feature_in_sw_mode(default), None => Ok(default),
        }
    }
    /// Original Canvas.drawPicture's endRecording/save/draw/normal-only restore.
    /// # Safety
    /// Same Canvas/Picture and actual enclosing subclass roots are retained.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn draw_picture(&self, picture: Option<&crate::native_picture::Picture>) -> Result<(), CallbackFailure> {
        let picture = picture.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(subclass) = self.subclass.as_ref() { subclass.before_draw_picture(picture)?; }
        picture.end_recording()?;
        let count = self.save();
        picture.draw_to(self)?;
        self.restore_to_count(count)
    }
    /// Original stretched drawPicture: save/translate/short-circuit dimensions,
    /// inner virtual drawPicture and normal-only restore.
    /// # Safety
    /// Same actual Canvas/Picture and subclass roots, with original serialized caller.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn draw_picture_in_rect(&self, picture: Option<&crate::native_picture::Picture>, bounds: Option<[f32; 4]>)
        -> Result<(), CallbackFailure> {
        self.save();
        let bounds = bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.translate(bounds[0], bounds[1]);
        let picture = picture.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if picture.width()? > 0 && picture.height()? > 0 {
            self.scale((bounds[2] - bounds[0]) / picture.width()? as f32,
                (bounds[3] - bounds[1]) / picture.height()? as f32);
        }
        self.draw_picture(Some(picture))?;
        self.restore()
    }
    /// Same peer borrow; the actual serialized caller retains this Canvas throughout use.
    pub fn native_handle(&self) -> *mut c_void {
        self.native.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .map_or(std::ptr::null_mut(), |peer| peer.0.as_ptr())
    }
    /// Original Canvas is a software renderer, independent of its current bitmap.
    pub fn is_hardware_accelerated(&self) -> bool { false }
    /// Original final mBitmap field is retained, not a copied native bitmap.
    pub fn bitmap(&self) -> Option<CanvasBitmap> {
        self.bitmap.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Original Canvas.getDensity.
    pub fn density(&self) -> i32 { self.density.load(Ordering::Relaxed) }
    /// Original Canvas.setDensity: bitmap field first, then this Canvas field.
    pub fn set_density(&self, density: i32) {
        if let Some(bitmap) = self.bitmap() { bitmap.set_density(density); }
        self.density.store(density, Ordering::Relaxed);
    }
    /// Original BaseCanvas.setScreenDensity.
    pub fn set_screen_density(&self, density: i32) { self.screen_density.store(density, Ordering::Relaxed); }
    /// Same original inherited screen density, retained independently of target bitmap.
    pub fn screen_density(&self) -> i32 { self.screen_density.load(Ordering::Relaxed) }
    /// Original BaseCanvas software hardware-feature opt-in field.
    pub fn set_hw_features_in_sw_mode_enabled(&self, enabled: bool) {
        self.allow_hardware_features_in_software.store(enabled, Ordering::Relaxed);
    }
    /// Original BaseCanvas flag read, not a claim that the peer is hardware accelerated.
    pub fn is_hw_features_in_sw_mode_enabled(&self) -> bool {
        self.allow_hardware_features_in_software.load(Ordering::Relaxed)
    }
    /// Original Canvas.release: zero wrapper before finalizer, only once.
    /// # Safety
    /// Original serialized caller has retired native draws before releasing this object.
    pub unsafe fn release(&self) {
        let retired = self.native.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(retired);
    }
    /// Original retained mDrawFilter, distinct from its nullable native peer.
    pub fn draw_filter(&self) -> Option<Arc<DrawFilter>> {
        self.filter.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Original raster limit constant; no RecordingCanvas property/pool is initialized.
    pub fn maximum_bitmap_width(&self) -> i32 { 32766 }
    /// Original raster limit constant.
    pub fn maximum_bitmap_height(&self) -> i32 { 32766 }
    /// Original bitmap Canvas constructor: mutable check precedes BaseCanvas validation.
    /// # Safety
    /// The same Bitmap/source remains serialized through native peer creation.
    pub unsafe fn new_with_bitmap(bitmap: Option<CanvasBitmap>) -> Result<Arc<Self>, CallbackFailure> {
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !bitmap.is_mutable() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Immutable bitmap passed to Canvas constructor".to_utf16_vec())));
        }
        super::base_canvas::throw_if_cannot_draw(&bitmap)?;
        if bitmap.config()? == Some(7) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Software rendering doesn't support hardware bitmaps".to_utf16_vec())));
        }
        let mut raw = std::ptr::null_mut();
        bitmap.with_canvas_peer(&mut |peer| { raw = native_graphics_canvas_create_bitmap(peer); })?;
        let raw = NonNull::new(raw).expect("original Canvas::create_canvas returns a new raster peer");
        let value = Arc::new_cyclic(|self_reference| Self {
            self_reference: self_reference.clone(),
            native: Mutex::new(Some(NativeCanvas(raw))), filter: Mutex::new(None),
            bitmap: Mutex::new(Some(bitmap.clone())),
            density: std::sync::atomic::AtomicI32::new(bitmap.density()),
            screen_density: std::sync::atomic::AtomicI32::new(0),
            allow_hardware_features_in_software: std::sync::atomic::AtomicBool::new(false),
            subclass: None,
        });
        Ok(value)
    }
    /// Original Canvas.setBitmap commits native device, density, preserved matrix, then mBitmap.
    /// # Safety
    /// Same live Canvas/Bitmap; no peer borrow survives the synchronous mature call.
    pub unsafe fn set_bitmap(&self, bitmap: Option<CanvasBitmap>) -> Result<(), CallbackFailure> {
        if let Some(subclass) = self.subclass.as_ref() { subclass.before_set_bitmap()?; }
        let preserved = if bitmap.is_some() && compatibility::set_bitmap() { Some(self.get_matrix()?) } else { None };
        if let Some(bitmap) = bitmap.as_ref() {
            if !bitmap.is_mutable() { return Err(native_throwable_sdk::illegal_state_message(None)); }
            super::BaseCanvas::cannot_draw_bitmap(self,bitmap)?;
            bitmap.with_canvas_peer(&mut |peer| { native_graphics_canvas_set_bitmap(self.native_handle(), peer); })?;
            self.density.store(bitmap.density(), Ordering::Relaxed);
        } else {
            native_graphics_canvas_set_bitmap(self.native_handle(), std::ptr::null_mut());
            self.density.store(0, Ordering::Relaxed);
        }
        if let Some(mut matrix) = preserved { self.set_matrix(Some(&mut matrix))?; }
        let retired = std::mem::replace(&mut *self.bitmap.lock().unwrap_or_else(|e| e.into_inner()), bitmap);
        drop(retired);
        Ok(())
    }
    /// Original Canvas.isOpaque delegates to the actual current device.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn is_opaque(&self) -> bool { native_graphics_canvas_is_opaque(self.native_handle()) }
    /// Original current target width.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn width(&self) -> i32 { native_graphics_canvas_width(self.native_handle()) }
    /// Original current target height.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn height(&self) -> i32 { native_graphics_canvas_height(self.native_handle()) }
    /// Original Canvas.save with MATRIX|CLIP flags.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn save(&self) -> i32 { self.save_flags(3) }
    /// Original legacy save flags are passed unchanged; layer-only validation is separate.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn save_flags(&self, flags: i32) -> i32 { native_graphics_canvas_save(self.native_handle(), flags) }
    /// Original raster restore rejects underflow, regardless of target SDK.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn restore(&self) -> Result<(), CallbackFailure> {
        let mut restored = false;
        self.with_raster_pixels(&mut || restored = native_graphics_canvas_restore(self.native_handle()));
        if !restored {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Underflow in restore - more restores than saves".to_utf16_vec())));
        }
        Ok(())
    }
    /// Original actual peer save-count query.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn save_count(&self) -> i32 { native_graphics_canvas_save_count(self.native_handle()) }
    /// Original raster restoreToCount negative/zero check precedes mature peer mutation.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn restore_to_count(&self, count: i32) -> Result<(), CallbackFailure> {
        if count < 1 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Underflow in restoreToCount - more restores than saves".to_utf16_vec()))); }
        self.with_raster_pixels(&mut || native_graphics_canvas_restore_to_count(self.native_handle(), count));
        Ok(())
    }
    /// Original nullable layer bounds read the actual clip before validating flags.
    /// # Safety
    /// Same Canvas and same nullable mature Paint peer, retained through this call.
    pub unsafe fn save_layer(&self, bounds: Option<[f32; 4]>, paint: Option<&mut crate::native_graphics_paint::Paint>, flags: i32)
        -> Result<i32, CallbackFailure> {
        let bounds = match bounds { Some(bounds) => bounds, None => {
            let mut clip = [0; 4]; self.get_clip_bounds(&mut clip)?; clip.map(|v| v as f32)
        }};
        compatibility::check_layer_flags(flags)?;
        let paint = crate::native_graphics_paint::borrow_native(
            paint.map_or(std::ptr::null(), |paint| paint.as_borrowed_native_handle()))?;
        let mut count = 0;
        self.with_paint_pixels(&paint, &mut || {
            count = native_graphics_canvas_save_layer(self.native_handle(), bounds.as_ptr(), paint.as_ptr());
        })?;
        Ok(count)
    }
    /// Original saveLayerAlpha clamps alpha only after original layer-flag validation.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn save_layer_alpha(&self, bounds: Option<[f32; 4]>, alpha: i32, flags: i32)
        -> Result<i32, CallbackFailure> {
        let bounds = match bounds { Some(bounds) => bounds, None => {
            let mut clip = [0; 4]; self.get_clip_bounds(&mut clip)?; clip.map(|v| v as f32)
        }};
        compatibility::check_layer_flags(flags)?;
        let mut count = 0;
        self.with_raster_pixels(&mut || {
            count = native_graphics_canvas_save_layer_alpha(self.native_handle(), bounds.as_ptr(), alpha.clamp(0, 255));
        });
        Ok(count)
    }
    /// Original saveUnclippedLayer passes integer bounds unchanged.
    /// # Safety
    /// Same serialized live Canvas peer.
    pub unsafe fn save_unclipped_layer(&self, bounds: [i32; 4]) -> i32 {
        let mut count = 0;
        self.with_raster_pixels(&mut || {
            count = native_graphics_canvas_save_unclipped_layer(self.native_handle(), bounds.as_ptr());
        });
        count
    }
    /// Original restoreUnclippedLayer uses the same nonnullable Paint.
    /// # Safety
    /// Caller retains the actual Paint peer; the same Canvas caller is serialized.
    pub unsafe fn restore_unclipped_layer(&self, count: i32, paint: Option<&mut crate::native_graphics_paint::Paint>) -> Result<(), CallbackFailure> {
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint=crate::native_graphics_paint::borrow_native(paint.as_native_handle())?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_restore_unclipped_layer(self.native_handle(), count, paint.as_ptr()))?;
        Ok(())
    }
    /// Original getMatrix writes the same supplied Matrix.
    /// # Safety
    /// Same serialized live Canvas and exclusive original Matrix output.
    pub unsafe fn get_matrix_into(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        if let Some(subclass) = self.subclass.as_ref() { return subclass.get_matrix(self, matrix); }
        self.get_matrix_into_super(matrix)
    }
    /// Original superclass getMatrix, called by its actual subtype override.
    /// # Safety
    /// Same serialized live Canvas and exclusive Matrix output.
    pub unsafe fn get_matrix_into_super(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_graphics_canvas_get_matrix(self.native_handle(), matrix.native_handle_for_render_node());
        Ok(())
    }
    /// Original getMatrix convenience allocates a distinct Matrix before querying.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn get_matrix(&self) -> Result<Matrix, CallbackFailure> {
        let mut matrix = Matrix::new(); self.get_matrix_into(Some(&mut matrix))?; Ok(matrix)
    }
    /// Original nullable setMatrix uses native identity for null.
    /// # Safety
    /// Same serialized live Canvas and original Matrix borrow.
    pub unsafe fn set_matrix(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        if let Some(subclass) = self.subclass.as_ref() { return subclass.set_matrix(self, matrix); }
        self.set_matrix_super(matrix)
    }
    /// Original superclass setMatrix, not a second cached transform.
    /// # Safety
    /// Same serialized live Canvas and Matrix borrow.
    pub unsafe fn set_matrix_super(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        native_graphics_canvas_set_matrix(self.native_handle(), matrix.map_or(0, Matrix::native_handle_for_render_node));
        Ok(())
    }
    /// Original concat(null) is a genuine no-op, not a missing parameter substitute.
    /// # Safety
    /// Same serialized live Canvas and original Matrix borrow.
    pub unsafe fn concat(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        if let Some(matrix) = matrix { native_graphics_canvas_concat(self.native_handle(), matrix.native_handle_for_render_node()); }
        Ok(())
    }
    /// Original translate skips exactly two floating zero values.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn translate(&self, x: f32, y: f32) {
        if x != 0.0 || y != 0.0 { native_graphics_canvas_translate(self.native_handle(), x, y); }
    }
    /// Original scale skips exactly two unit values.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn scale(&self, x: f32, y: f32) {
        if x != 1.0 || y != 1.0 { native_graphics_canvas_scale(self.native_handle(), x, y); }
    }
    /// Original pivot scale preserves all three sequential transformations.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn scale_pivot(&self, x: f32, y: f32, px: f32, py: f32) {
        if x == 1.0 && y == 1.0 { return; } self.translate(px, py); self.scale(x, y); self.translate(-px, -py);
    }
    /// Original rotate skips only floating zero.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn rotate(&self, degrees: f32) {
        if degrees != 0.0 { native_graphics_canvas_rotate(self.native_handle(), degrees); }
    }
    /// Original pivot rotate sequence.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn rotate_pivot(&self, degrees: f32, x: f32, y: f32) {
        if degrees == 0.0 { return; } self.translate(x, y); self.rotate(degrees); self.translate(-x, -y);
    }
    /// Original skew skips only two floating zero values.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn skew(&self, x: f32, y: f32) {
        if x != 0.0 || y != 0.0 { native_graphics_canvas_skew(self.native_handle(), x, y); }
    }
    /// Original Region.Op validation before rectangle primitive fields/peer call.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn clip_rect_op(&self, rect: [f32; 4], op: i32) -> Result<bool, CallbackFailure> {
        compatibility::check_clip_op(op)?;
        let value = native_graphics_canvas_clip_rect(self.native_handle(), rect.as_ptr(), op);
        Ok(value)
    }
    /// Original INTERSECT convenience.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn clip_rect(&self, left: f32, top: f32, right: f32, bottom: f32) -> bool {
        native_graphics_canvas_clip_rect(self.native_handle(), [left, top, right, bottom].as_ptr(), 1)
    }
    /// Original deprecated clipRegion always returns false without reading its arguments.
    pub fn clip_region(&self) -> bool { false }
    /// Original clipPath validates Region.Op before the nullable Path read.
    /// # Safety
    /// Actual Canvas and exclusively borrowed original Path survive return.
    pub unsafe fn clip_path(&self,path:Option<&mut crate::native_graphics_path::Path>,op:i32)
        -> Result<bool,CallbackFailure> {
        compatibility::check_clip_op(op)?;
        let path=path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let result=native_graphics_canvas_clip_path(self.native_handle(),path,op);
        Ok(result)
    }
    /// Original Path quickReject ignores deprecated EdgeType and reads the real
    /// path, preserving its conservative mature bounds calculation.
    /// # Safety
    /// Same Canvas and exclusively borrowed original Path.
    pub unsafe fn quick_reject_path(&self,path:Option<&mut crate::native_graphics_path::Path>)
        -> Result<bool,CallbackFailure> {
        let path=path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let result=native_graphics_canvas_quick_reject_path(self.native_handle(),path);
        Ok(result)
    }
    /// Original conservative actual peer rejection.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn quick_reject(&self, left: f32, top: f32, right: f32, bottom: f32) -> bool {
        native_graphics_canvas_quick_reject(self.native_handle(), [left, top, right, bottom].as_ptr())
    }
    /// Original clip-bounds rounded into the caller's same rectangle, empty on false.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn get_clip_bounds(&self, output: &mut [i32; 4]) -> Result<bool, CallbackFailure> {
        let result = native_graphics_canvas_get_clip_bounds(self.native_handle(), output.as_mut_ptr());
        Ok(result)
    }
    /// Original opaque integer color and blend-mode primitive, including CLEAR.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn draw_color_mode(&self, color: u32, mode: i32) -> Result<(), CallbackFailure> {
        self.with_raster_pixels(&mut || native_graphics_canvas_draw_color(self.native_handle(), color, mode));
        Ok(())
    }
    /// Original default SRC_OVER color overload.
    /// # Safety
    /// Same serialized live Canvas.
    pub unsafe fn draw_color(&self, color: u32) -> Result<(), CallbackFailure> { self.draw_color_mode(color, 3) }
    /// Original raster Canvas.enableZ/disableZ have empty bodies.
    pub fn enable_z(&self, _enabled: bool) {}
}

extern "C" {
    // ABI-INTEROP: CanvasJNI::drawRect
    fn native_recording_canvas_draw_rect(canvas:*mut c_void,l:f32,t:f32,r:f32,b:f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawTextString
    fn native_recording_canvas_draw_text(canvas:*mut c_void,text:*const u16,length:usize,x:f32,y:f32,bidi:i32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::initRaster
    fn native_graphics_canvas_create_bitmap(peer: *mut c_void) -> *mut c_void;
    // ABI-INTEROP: CanvasJNI::setBitmap
    fn native_graphics_canvas_set_bitmap(canvas: *mut c_void, peer: *mut c_void);
    // ABI-INTEROP: CanvasJNI::isOpaque
    fn native_graphics_canvas_is_opaque(canvas: *mut c_void) -> bool;
    // ABI-INTEROP: CanvasJNI::getWidth
    fn native_graphics_canvas_width(canvas: *mut c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::getHeight
    fn native_graphics_canvas_height(canvas: *mut c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::save
    fn native_graphics_canvas_save(canvas: *mut c_void, flags: i32) -> i32;
    // ABI-INTEROP: CanvasJNI::restore
    fn native_graphics_canvas_restore(canvas: *mut c_void) -> bool;
    // ABI-INTEROP: CanvasJNI::getSaveCount
    fn native_graphics_canvas_save_count(canvas: *mut c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::restoreToCount
    fn native_graphics_canvas_restore_to_count(canvas: *mut c_void, count: i32);
    // ABI-INTEROP: CanvasJNI::saveLayer
    fn native_graphics_canvas_save_layer(canvas: *mut c_void, rect: *const f32, paint: *const c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::saveLayerAlpha
    fn native_graphics_canvas_save_layer_alpha(canvas: *mut c_void, rect: *const f32, alpha: i32) -> i32;
    // ABI-INTEROP: CanvasJNI::saveUnclippedLayer
    fn native_graphics_canvas_save_unclipped_layer(canvas: *mut c_void, rect: *const i32) -> i32;
    // ABI-INTEROP: CanvasJNI::restoreUnclippedLayer
    fn native_graphics_canvas_restore_unclipped_layer(canvas: *mut c_void, count: i32, paint: *const c_void);
    // ABI-INTEROP: CanvasJNI::getMatrix
    fn native_graphics_canvas_get_matrix(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::setMatrix
    fn native_graphics_canvas_set_matrix(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::concat
    fn native_graphics_canvas_concat(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::translate
    fn native_graphics_canvas_translate(canvas: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: CanvasJNI::scale
    fn native_graphics_canvas_scale(canvas: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: CanvasJNI::rotate
    fn native_graphics_canvas_rotate(canvas: *mut c_void, degrees: f32);
    // ABI-INTEROP: CanvasJNI::skew
    fn native_graphics_canvas_skew(canvas: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: CanvasJNI::clipRect
    fn native_graphics_canvas_clip_rect(canvas: *mut c_void, rect: *const f32, op: i32) -> bool;
    // ABI-INTEROP: CanvasJNI::quickRejectRect
    fn native_graphics_canvas_quick_reject(canvas: *mut c_void, rect: *const f32) -> bool;
    // ABI-INTEROP: CanvasJNI::getClipBounds
    fn native_graphics_canvas_get_clip_bounds(canvas: *mut c_void, output: *mut i32) -> bool;
    // ABI-INTEROP: CanvasJNI::clipPath
    fn native_graphics_canvas_clip_path(canvas:*mut c_void,path:*const c_void,op:i32)->bool;
    // ABI-INTEROP: CanvasJNI::quickRejectPath
    fn native_graphics_canvas_quick_reject_path(canvas:*mut c_void,path:*const c_void)->bool;
    // ABI-INTEROP: CanvasJNI::drawColor
    fn native_graphics_canvas_draw_color(canvas: *mut c_void, color: u32, mode: i32);
}

