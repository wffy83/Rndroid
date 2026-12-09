// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! BaseCanvas/BaseRecordingCanvas original draw dispatch over the same actual
//! Canvas peer. FastNative is only a VM calling convention; mature HWUI methods
//! still dispatch virtually to the raster or recording implementation.
//! Those mature draw/state methods have no Native callback-failure producer.
//! Real argument/virtual Paint/Picture validation returns directly; RenderNode
//! finish/discard/finalization and rendered-frame callbacks carry their own result.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Canvas, CanvasBitmap, CanvasNinePatch, CanvasMesh, CanvasMeasuredText};
use crate::native_graphics_paint::Paint;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::Arc;

/// Original BaseCanvas object fields/protected methods. This trait translates
/// that one existing inheritance relationship, not a rendering registry.
pub trait BaseCanvas {
    /// Original integer drawColor, including nullable Mode dereference.
    /// # Safety
    /// Same actual live Canvas/source is serialized through mature drawing.
    unsafe fn draw_color_int(&self,color:u32,mode:Option<i32>)->Result<(),CallbackFailure>{
        let mode=mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.with_raster_pixels(&mut || native_graphics_canvas_draw_color(self.native_canvas(),color,mode));
        Ok(())
    }
    /// Original integer ARGB packing, including Java's unmasked shift/or values.
    /// # Safety
    /// Original same live Canvas is retained and serialized through drawing.
    unsafe fn draw_argb(&self,a:i32,r:i32,g:i32,b:i32)->Result<(),CallbackFailure> {
        self.draw_color_int(((a as u32)<<24)|((r as u32)<<16)|((g as u32)<<8)|(b as u32),Some(3))
    }
    /// Original RGB overload supplies alpha 255, without clamping components.
    /// # Safety
    /// Original same live Canvas is retained and serialized through drawing.
    unsafe fn draw_rgb(&self,r:i32,g:i32,b:i32)->Result<(),CallbackFailure>{
        self.draw_argb(255,r,g,b)
    }
    /// Borrow the actual retained raster/recording peer for synchronous draw.
    fn native_canvas(&self) -> *mut c_void;
    /// The actual mutable bitmap whose pixels the raster device uses.
    fn raster_bitmap(&self) -> Option<CanvasBitmap> { None }

    /// Tracks the original mutable inputs of a recorded draw.
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, _inputs: &[CanvasBitmap]) {}

    /// Orders a native raster operation with access through the same Bitmap.
    /// # Safety
    /// The synchronous drawing leaf never reenters or accesses this Bitmap via Rust.
    unsafe fn with_raster_pixels(&self, draw: &mut dyn FnMut()) {
        if let Some(target) = self.raster_bitmap() {
            target.with_pixels(draw);
        } else {
            draw();
        }
    }

    /// Serializes synchronous raster output with the actual shader inputs borrowed by Paint.
    /// # Safety
    /// The drawing leaf uses these peers synchronously and does not reenter their owners.
    unsafe fn with_paint_pixels(&self, paint: &crate::native_graphics_paint::NativePaintBorrow<'_>,
        draw: &mut dyn FnMut()) -> Result<(), CallbackFailure> {
        #[cfg(native_framework_libcore)]
        if !paint.shader_bitmaps().is_empty() {
            return self.with_captured_bitmap_pixels(None, paint.shader_bitmaps(), &mut |_| draw());
        }
        #[cfg(not(native_framework_libcore))]
        let _ = paint;
        self.with_raster_pixels(draw);
        Ok(())
    }

    /// Borrows a live source Bitmap together with any original Paint shader inputs.
    /// # Safety
    /// The native drawing leaf uses those peers synchronously without reentering them.
    unsafe fn with_bitmap_and_paint_pixels(&self, source: &CanvasBitmap,
        paint: &crate::native_graphics_paint::NativePaintBorrow<'_>,
        draw: &mut dyn FnMut(*mut c_void)) -> Result<(), CallbackFailure> {
        #[cfg(native_framework_libcore)]
        if !paint.shader_bitmaps().is_empty() {
            return self.with_captured_bitmap_pixels(Some(source), paint.shader_bitmaps(), draw);
        }
        #[cfg(not(native_framework_libcore))]
        let _ = paint;
        self.with_bitmap_pixels(source, draw)
    }

    /// Holds captured Bitmap sources for one synchronous replay into a raster target.
    /// Captured images already hold their native storage, including after Bitmap.recycle.
    /// # Safety
    /// The leaf does not reenter a Bitmap or save a direct source's peer.
    #[cfg(native_framework_libcore)]
    unsafe fn with_captured_bitmap_pixels(&self, source: Option<&CanvasBitmap>,
        captured: &[CanvasBitmap], draw: &mut dyn FnMut(*mut c_void))
        -> Result<(), CallbackFailure> {
        if self.hardware_accelerated() {
            if let Some(source) = source {
                self.with_bitmap_pixels(source, draw)?;
            } else {
                draw(std::ptr::null_mut());
            }
            self.retain_bitmap_inputs(captured);
            return Ok(());
        }
        let target = self.raster_bitmap();
        let mut bitmaps: Vec<_> = captured.iter().chain(source).chain(target.as_ref()).collect();
        bitmaps.sort_unstable_by_key(|bitmap| Arc::as_ptr(bitmap).addr());
        bitmaps.dedup_by(|a, b| Arc::ptr_eq(a, b));
        let locks: Vec<_> = bitmaps.iter().map(|bitmap| bitmap.lock_canvas_pixels()).collect();
        let peer = if let Some(source) = source {
            let index = bitmaps.binary_search_by_key(&Arc::as_ptr(source).addr(), |bitmap|
                Arc::as_ptr(bitmap).addr()).expect("the direct source is included in the draw");
            match locks[index].live_peer() {
                Some(peer) => peer,
                None => {
                    drop(locks);
                    return Err(source.recycled_canvas_failure());
                }
            }
        } else {
            std::ptr::null_mut()
        };
        {
            // Acquire the native writer gate only after all Rust owners. A
            // caller holding one of those owners can be waiting for RenderThread.
            let _write = target.as_ref().map(|target| {
                let index = bitmaps.binary_search_by_key(&Arc::as_ptr(target).addr(), |bitmap|
                    Arc::as_ptr(bitmap).addr()).expect("the target is included in the draw");
                locks[index].write()
            });
            draw(peer);
        }
        if let Some(source) = source.filter(|source| source.is_mutable()) {
            self.retain_bitmap_inputs(std::slice::from_ref(source));
        }
        self.retain_bitmap_inputs(captured);
        Ok(())
    }

    /// Borrows the source peer and the original raster target through a native blit.
    /// # Safety
    /// The drawing leaf may only use these pixels via the mature peer. It must
    /// return without transferring the peer or reentering either Bitmap.
    unsafe fn with_bitmap_pixels(&self, source: &CanvasBitmap, draw: &mut dyn FnMut(*mut c_void))
        -> Result<(), CallbackFailure> {
        let target = self.raster_bitmap();
        #[cfg(native_framework_libcore)]
        if let Some(target) = target {
            let (first, second) = if Arc::as_ptr(&target).addr() <= Arc::as_ptr(source).addr() {
                (&target, source)
            } else {
                (source, &target)
            };
            let first_pixels = first.lock_canvas_pixels();
            let second_pixels = (!Arc::ptr_eq(first, second)).then(|| second.lock_canvas_pixels());
            let (output, input) = match second_pixels.as_ref() {
                Some(second_pixels) if Arc::ptr_eq(first, &target) => (&first_pixels, second_pixels),
                Some(second_pixels) => (second_pixels, &first_pixels),
                None => (&first_pixels, &first_pixels),
            };
            if let Some(peer) = input.live_peer() {
                let _write = output.write();
                draw(peer);
                return Ok(());
            }
        } else {
            source.with_canvas_peer(draw)?;
            if source.is_mutable() {
                self.retain_bitmap_inputs(std::slice::from_ref(source));
            }
            return Ok(());
        }
        #[cfg(native_framework_libcore)]
        return Err(source.recycled_canvas_failure());

        #[cfg(not(native_framework_libcore))]
        match target.as_ref().filter(|target| !Arc::ptr_eq(target, source)) {
            Some(target) if Arc::as_ptr(target).cast::<()>().addr() < Arc::as_ptr(source).cast::<()>().addr() => {
                let mut result = Ok(());
                target.with_pixels(&mut || result = source.with_canvas_peer(draw));
                result
            }
            Some(target) => source.with_canvas_peer(&mut |peer| target.with_pixels(&mut || draw(peer))),
            None => source.with_canvas_peer(draw),
        }
    }
    /// Original virtual isHardwareAccelerated.
    fn hardware_accelerated(&self) -> bool;
    /// Original BaseCanvas.mDensity.
    fn canvas_density(&self) -> i32;
    /// Original BaseCanvas.mScreenDensity.
    fn canvas_screen_density(&self) -> i32;
    /// Original protected onHwFeatureInSwMode, including PictureCanvas override.
    fn on_hardware_feature_in_software(&self) -> Result<bool, CallbackFailure>;
    /// Original virtual throwIfCannotDraw. RecordingCanvas extends this with
    /// its original MAX_BITMAP_SIZE check; no inferred class/readiness value.
    fn cannot_draw_bitmap(&self, bitmap: &CanvasBitmap) -> Result<(), CallbackFailure> {
        super::base_canvas::throw_if_cannot_draw(bitmap)?;
        if !self.hardware_accelerated() && bitmap.config()? == Some(7)
            && self.on_hardware_feature_in_software()? {
            return Err(iae("Software rendering doesn't support hardware bitmaps"));
        }
        Ok(())
    }
    /// Original software-only recursive Shader check. It is before native
    /// Paint refresh, and does not manufacture a Shader when the field is null.
    /// # Safety
    /// Actual exclusive Paint/Shader/Canvas and their sources survive this check.
    unsafe fn check_paint_software(&self, paint: &mut Option<&mut Paint>) -> Result<(), CallbackFailure> {
        if self.hardware_accelerated() { return Ok(()); }
        if let Some(paint) = paint {
            if let Some(shader) = crate::native_graphics_paint::shader(paint.as_native_handle()) {
                shader.check_software(&mut || self.on_hardware_feature_in_software())?;
            }
        }
        Ok(())
    }
    /// Original drawPaint including nonnull Paint dereference after SW check.
    /// # Safety
    /// Actual Canvas and exclusive same Paint are serialized and retained.
    unsafe fn draw_paint(&self, mut paint: Option<&mut Paint>) -> Result<(), CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let native = paint_native(paint, true)?;
        self.with_paint_pixels(&native, &mut || native_graphics_canvas_draw_paint(self.native_canvas(), native.as_ptr()))?;
        Ok(())
    }
    /// Original drawPoint.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_point(&self, x:f32,y:f32,mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_point(self.native_canvas(),x,y,paint.as_ptr()))?;
        Ok(())
    }
    /// Original offset/count drawPoints; native JNI range guard executes after
    /// Paint.getNativeInstance, and remains bounded without a Java array pin.
    /// # Safety
    /// Points and the same objects survive synchronous native return.
    unsafe fn draw_points(&self,points:Option<&[f32]>,offset:i32,count:i32,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        let points = points.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let points = range(points,offset,count)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_points(self.native_canvas(),points.as_ptr(),count,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original drawLine.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_line(&self, endpoints:[f32;4],mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_line(self.native_canvas(),endpoints.as_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original offset/count drawLines, including original native range guard.
    /// # Safety
    /// Same actual Canvas, points and exclusive retained Paint.
    unsafe fn draw_lines(&self,points:Option<&[f32]>,offset:i32,count:i32,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        let points = points.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let points = range(points,offset,count)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_lines(self.native_canvas(),points.as_ptr(),count,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original RectF drawRect: SW check, nullable Rect dereference, then Paint.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_rect(&self,rect:Option<[f32;4]>,mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let rect = rect.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_rect(self.native_canvas(),rect.as_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original float drawOval (RectF overload's null guard remains at its caller).
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_oval(&self,rect:[f32;4],mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_oval(self.native_canvas(),rect.as_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original drawCircle, preserving NaN/negative geometry for mature HWUI.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_circle(&self,x:f32,y:f32,radius:f32,mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_circle(self.native_canvas(),x,y,radius,paint.as_ptr()))?;
        Ok(())
    }
    /// Original float drawArc, no invented finite-value validation.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_arc(&self,rect:[f32;4],start:f32,sweep:f32,center:bool,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_arc(self.native_canvas(),rect.as_ptr(),start,sweep,center,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original drawRoundRect.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_round_rect(&self,rect:Option<[f32;4]>,x:f32,y:f32,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let rect = rect.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_round_rect(self.native_canvas(),rect.as_ptr(),x,y,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original scalar-radius double-round-rect evaluation order.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint.
    unsafe fn draw_double_round_rect(&self,outer:Option<[f32;4]>,outer_radii:[f32;2],
        inner:Option<[f32;4]>,inner_radii:[f32;2],mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let outer = outer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inner = inner.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_double_round_rect(self.native_canvas(),outer.as_ptr(),outer_radii.as_ptr(),
                inner.as_ptr(),inner_radii.as_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original radii-array checks precede both nullable Rect dereferences.
    /// # Safety
    /// Same actual Canvas and exclusive retained Paint; arrays survive call.
    unsafe fn draw_double_round_rect_radii(&self,outer:Option<[f32;4]>,outer_radii:Option<&[f32]>,
        inner:Option<[f32;4]>,inner_radii:Option<&[f32]>,mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        if self.hardware_accelerated() {
            // BaseRecordingCanvas deliberately has no BaseCanvas Java radii
            // validation. Rect fields and Paint getter precede the original
            // GetFloatArrayRegion(outer,0,8) then inner read. Keep that order
            // and its NPE/AIOBE instead of importing the SW exact-length IAE.
            let outer=outer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let inner=inner.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let paint=paint_native(paint,true)?;
            let outer_radii=outer_radii.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let outer_radii=range(outer_radii,0,8)?;
            let inner_radii=inner_radii.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let inner_radii=range(inner_radii,0,8)?;
            self.with_paint_pixels(&paint, &mut || {
                native_graphics_canvas_draw_double_round_rect_radii(self.native_canvas(),
                    outer.as_ptr(),outer_radii.as_ptr(),inner.as_ptr(),inner_radii.as_ptr(),paint.as_ptr());
            })?;
            return Ok(());
        }
        self.check_paint_software(&mut paint)?;
        let (Some(inner_radii),Some(outer_radii)) = (inner_radii,outer_radii) else {
            return Err(iae("Both inner and outer radii arrays must contain exactly 8 values")); };
        if inner_radii.len()!=8 || outer_radii.len()!=8 {
            return Err(iae("Both inner and outer radii arrays must contain exactly 8 values")); }
        let outer = outer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inner = inner.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_double_round_rect_radii(self.native_canvas(),outer.as_ptr(),outer_radii.as_ptr(),
                inner.as_ptr(),inner_radii.as_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original drawPath: shader check, actual same Path, then native Paint.
    /// # Safety
    /// Same actual Canvas, exclusively borrowed Path/Paint through return.
    unsafe fn draw_path(&self,path:Option<&mut crate::native_graphics_path::Path>,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_path(self.native_canvas(),path,paint.as_ptr()))?;
        Ok(())
    }
    /// Original hidden drawRegion on the allocating Region's mature peer.
    /// # Safety
    /// Same actual Canvas, Region and exclusive retained Paint.
    unsafe fn draw_region(&self,region:Option<&crate::native_graphics_region_client::Region>,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let region = region.ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_native_handle();
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_region(self.native_canvas(),region,paint.as_ptr()))?;
        Ok(())
    }
    /// Original long Color lookup/native RGB validation before nullable Mode.
    /// # Safety
    /// Same actual Canvas; original palette/native profile survives return.
    unsafe fn draw_color_long(&self,color:u64,mode:Option<i32>) -> Result<(),CallbackFailure> {
        let space = crate::native_color_space::color_space_for_id((color & 63) as i32)?;
        let native_space = space.native_instance()?;
        let mode = mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let components = crate::native_color_space::components_for_long(color);
        self.with_raster_pixels(&mut || {
            native_graphics_canvas_draw_color_long(self.native_canvas(),components.as_ptr(),native_space,mode);
        });
        Ok(())
    }
    /// Original Bitmap/position overload: virtual validation then Shader check.
    /// # Safety
    /// Actual Canvas/Bitmap/Paint are retained/serialized through native return.
    unsafe fn draw_bitmap(&self,bitmap:Option<&CanvasBitmap>,x:f32,y:f32,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,false)?;
        let density = bitmap.density();
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap(self.native_canvas(),peer,x,y,paint.as_ptr(),
            self.canvas_density(),self.canvas_screen_density(),density))
    }
    /// Original Matrix overload intentionally does NOT call throwIfCannotDraw.
    /// # Safety
    /// Same actual Canvas/Bitmap/Matrix and exclusive Paint survive return.
    unsafe fn draw_bitmap_matrix(&self,bitmap:Option<&CanvasBitmap>,matrix:Option<&mut crate::native_graphics_matrix_client::Matrix>,
        mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        self.check_paint_software(&mut paint)?;
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle_for_render_node();
        let paint = paint_native(paint,false)?;
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap_matrix(self.native_canvas(),peer,matrix,paint.as_ptr()))
    }
    /// Original Rect/RectF destination overload: destination-null check is first.
    /// # Safety
    /// Same actual Canvas/Bitmap/Paint and four live Rect coordinates.
    unsafe fn draw_bitmap_rect(&self,bitmap:Option<&CanvasBitmap>,source:Option<[f32;4]>,destination:Option<[f32;4]>,
        mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,false)?;
        let source = source.unwrap_or_else(|| [0.,0.,bitmap.width() as f32,bitmap.height() as f32]);
        let density = bitmap.density();
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap_rect(self.native_canvas(),peer,
            source.as_ptr(),destination.as_ptr(),paint.as_ptr(),self.canvas_screen_density(),density))
    }
    /// Original NinePatch field/native/nullable-destination/density ordering.
    /// # Safety
    /// The actual patch/Bitmap/chunk/Canvas/Paint remain rooted through draw.
    unsafe fn draw_patch(&self,patch:Option<&dyn CanvasNinePatch>,bounds:Option<[f32;4]>,
        mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        let patch = patch.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = patch.bitmap().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_paint_software(&mut paint)?;
        let paint = paint_native(paint,false)?;
        let chunk = patch.native_chunk();
        let bounds = bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = patch.density()?;
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_nine_patch(self.native_canvas(),peer,chunk,
            bounds.as_ptr(),paint.as_ptr(),self.canvas_density(),density))
    }
    /// Original hidden punchHole; mature Canvas distinguishes SW/HW itself.
    /// # Safety
    /// Same actual Canvas/source and original serialized drawing caller.
    unsafe fn punch_hole(&self,bounds:[f32;4],x:f32,y:f32,alpha:f32) -> Result<(),CallbackFailure> {
        self.with_raster_pixels(&mut || {
            native_graphics_canvas_punch_hole(self.native_canvas(),bounds.as_ptr(),x,y,alpha);
        });
        Ok(())
    }
    /// Original deprecated array Bitmap: all Java checks and software Shader
    /// validation precede the legitimate zero-size return and native Paint read.
    /// layout is [offset,stride], position [x,y], and size [width,height];
    /// these are the original scalar fields, not prevalidated array ranges.
    /// # Safety
    /// Same actual Canvas/Paint and bounded actual color array survive return.
    unsafe fn draw_bitmap_colors(&self,colors:Option<&[u32]>,layout:[i32;2],position:[f32;2],
        size:[i32;2],alpha:bool,mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        let [offset,stride]=layout; let [x,y]=position; let [width,height]=size;
        if width<0 { return Err(iae("width must be >= 0")); }
        if height<0 { return Err(iae("height must be >= 0")); }
        if stride.wrapping_abs()<width { return Err(iae("abs(stride) must be >= width")); }
        let last = offset.wrapping_add(height.wrapping_sub(1).wrapping_mul(stride));
        let colors = colors.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if offset<0 || offset.wrapping_add(width)>colors.len() as i32
            || last<0 || last.wrapping_add(width)>colors.len() as i32 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
        self.check_paint_software(&mut paint)?;
        if width==0 || height==0 { return Ok(()); }
        let paint = paint_native(paint,false)?;
        let physical_last = i64::from(offset) + i64::from(height-1)*i64::from(stride);
        if physical_last<0 || physical_last+i64::from(width)>colors.len() as i64
            || i64::from(offset)+i64::from(width)>colors.len() as i64 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_bitmap_colors(self.native_canvas(),colors.as_ptr(),colors.len(),offset,stride,
                x,y,width,height,alpha,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original Bitmap mesh: checked fields, shader, zero-size short circuit,
    /// both array ranges, then actual Bitmap peer and nullable Paint.
    /// size is [meshWidth,meshHeight]; offsets are [vertexOffset,colorOffset].
    /// # Safety
    /// Actual same Canvas/Bitmap/Paint/arrays survive native return. Offset input
    /// is additionally physically bounded for the original JNI vertIndex*2 read.
    unsafe fn draw_bitmap_mesh(&self,bitmap:Option<&CanvasBitmap>,size:[i32;2],
        vertices:Option<&[f32]>,colors:Option<&[u32]>,offsets:[i32;2],
        mut paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        let [width,height]=size; let [vertex_offset,color_offset]=offsets;
        if (width|height|vertex_offset|color_offset)<0 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
        self.check_paint_software(&mut paint)?;
        if width==0 || height==0 { return Ok(()); }
        let count = width.wrapping_add(1).wrapping_mul(height.wrapping_add(1));
        let vertices = vertices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        range(vertices,vertex_offset,count.wrapping_mul(2))?;
        if let Some(colors)=colors { range(colors,color_offset,count)?; }
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,false)?;
        let (vertex_offset,color_offset) = if super::compatibility::version()<28 { (0,0) }
            else { (vertex_offset,color_offset) };
        let vertices = range(vertices,vertex_offset.wrapping_mul(2),count.wrapping_mul(2))?;
        let colors = match colors { Some(colors)=>Some(range(colors,color_offset,count)?),None=>None };
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap_mesh(self.native_canvas(),peer,width,height,
            vertices.as_ptr(),colors.map_or(std::ptr::null(),<[u32]>::as_ptr),paint.as_ptr()))
    }
    /// Original vertex arrays: validation uses texOffset but mature JNI reads
    /// texs+vertOffset. The latter real native borrow is also physically bounded.
    /// Each tuple retains its nullable original array and scalar offset;
    /// vertices/indices carry [offset,count] without slicing or early checks.
    /// # Safety
    /// Same actual Canvas/Paint and arrays remain valid through mature copy/draw.
    unsafe fn draw_vertices(&self,mode:Option<i32>,vertices:(Option<&[f32]>,[i32;2]),
        textures:(Option<&[f32]>,i32),colors:(Option<&[u32]>,i32),
        indices:(Option<&[u16]>,[i32;2]),mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        let (vertices,[vertex_offset,count])=vertices;
        let (textures,texture_offset)=textures; let (colors,color_offset)=colors;
        let (indices,[index_offset,index_count])=indices;
        let vertices = vertices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let vertices = range(vertices,vertex_offset,count)?;
        if let Some(textures)=textures { range(textures,texture_offset,count)?; }
        let colors = match colors { Some(colors)=>Some(range(colors,color_offset,count/2)?),None=>None };
        let indices = match indices { Some(indices)=>Some(range(indices,index_offset,index_count)?),None=>None };
        self.check_paint_software(&mut paint)?;
        let mode = mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint_native(paint,true)?;
        let textures = match textures { Some(textures)=>Some(range(textures,vertex_offset,count)?),None=>None };
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_vertices(self.native_canvas(),mode,count,vertices.as_ptr(),
                textures.map_or(std::ptr::null(),<[f32]>::as_ptr),colors.map_or(std::ptr::null(),<[u32]>::as_ptr),
                indices.map_or(std::ptr::null(),<[u16]>::as_ptr),index_count,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original meshes are HW-only unless actual software opt-in says otherwise.
    /// Null BlendMode defaults to MODULATE, not SRC_OVER.
    /// # Safety
    /// Same allocating Mesh, Canvas and exclusive Paint survive native return.
    unsafe fn draw_mesh(&self,mesh:Option<&dyn CanvasMesh>,mode:Option<i32>,paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        if !self.hardware_accelerated() && self.on_hardware_feature_in_software()? {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"software rendering doesn't support meshes".to_utf16_vec()))); }
        let mode = mode.unwrap_or(13);
        let mesh = mesh.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_mesh_wrapper();
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_mesh(self.native_canvas(),mesh,mode,paint.as_ptr()))?;
        Ok(())
    }
    /// Original glyph-array requireNonNull, count/ranges, actual Font and Paint.
    /// offsets is [glyphIdsOffset,positionsOffset], in original element units.
    /// # Safety
    /// All original array/Font/Canvas/Paint owners survive synchronous drawing.
    unsafe fn draw_glyphs(&self,ids:Option<&[i32]>,positions:Option<&[f32]>,offsets:[i32;2],
        count:i32,font:Option<&crate::native_graphics_font::Font>,paint:Option<&mut Paint>) -> Result<(),CallbackFailure> {
        let [id_offset,position_offset]=offsets;
        let ids = ids.ok_or_else(|| npe("glyphIds must not be null."))?;
        let positions = positions.ok_or_else(|| npe("positions must not be null."))?;
        let font = font.ok_or_else(|| npe("font must not be null."))?;
        let paint = paint.ok_or_else(|| npe("paint must not be null."))?;
        if count<0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        let id_end = id_offset.wrapping_add(count);
        if id_offset<0 || id_end>ids.len() as i32 {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("glyphIds must have at least {id_end} of elements").to_utf16_vec()))); }
        let position_end = position_offset.wrapping_add(count.wrapping_mul(2));
        if position_offset<0 || position_end>positions.len() as i32 {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("positions must have at least {position_end} of elements").to_utf16_vec()))); }
        let ids = range(ids,id_offset,count)?;
        let positions = range(positions,position_offset,count.wrapping_mul(2))?;
        let paint = paint_native(Some(paint),true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_glyphs(self.native_canvas(),ids.as_ptr(),positions.as_ptr(),count,font.native_ptr(),paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original char-array drawText keeps the selected range as its whole shaping
    /// context, not the full input array. String overload folds to this carrier.
    /// # Safety
    /// Same actual UTF16/Canvas/Paint remain valid throughout Minikin drawing.
    unsafe fn draw_text(&self,text:Option<&[u16]>,index:i32,count:i32,x:f32,y:f32,mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if (index|count|index.wrapping_add(count)|(text.len() as i32).wrapping_sub(index).wrapping_sub(count))<0 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        self.check_paint_software(&mut paint)?;
        let text = range(text,index,count)?;
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bidi = crate::native_graphics_paint::bidi_flags(paint.as_native_handle());
        let paint = paint_native(Some(paint),true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_text_run(self.native_canvas(),text.as_ptr(),count,0,count,0,count,x,y,bidi,paint.as_ptr(),std::ptr::null_mut());
        })?;
        Ok(())
    }
    /// Original full String drawText checks SW Shader before text.length and
    /// does not skip the empty case's actual Paint/native getter.
    /// # Safety
    /// Same UTF16 storage and actual Canvas/Paint are retained and serialized.
    unsafe fn draw_string_text(&self,text:Option<&[u16]>,x:f32,y:f32,
        mut paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
        self.check_paint_software(&mut paint)?;
        let text=text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bidi=crate::native_graphics_paint::bidi_flags(paint.as_native_handle());
        let paint=paint_native(Some(paint),true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_text_run(self.native_canvas(),text.as_ptr(),text.len() as i32,
                0,text.len() as i32,0,text.len() as i32,x,y,bidi,paint.as_ptr(),std::ptr::null_mut());
        })?;
        Ok(())
    }
    /// Original textRun null checks and wrapping range expression before shader.
    /// String/char[] carriers share this same native context; precomputed callers
    /// may pass their actual MeasuredText separately, never a fake layout.
    /// ranges is [index,count,contextIndex,contextCount], position is [x,y].
    /// # Safety
    /// Same actual UTF16/Canvas/Paint and optional MeasuredText survive return.
    unsafe fn draw_text_run(&self,text:Option<&[u16]>,ranges:[i32;4],
        position:[f32;2],rtl:bool,mut paint:Option<&mut Paint>,measured:Option<&dyn CanvasMeasuredText>)
        -> Result<(),CallbackFailure> {
        let [index,count,context_index,context_count]=ranges; let [x,y]=position;
        let text = text.ok_or_else(|| npe("text is null"))?;
        if paint.is_none() { return Err(npe("paint is null")); }
        if (index|count|context_index|context_count|index.wrapping_sub(context_index)
            |context_index.wrapping_add(context_count).wrapping_sub(index.wrapping_add(count))
            |(text.len() as i32).wrapping_sub(context_index.wrapping_add(context_count)))<0 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        self.check_paint_software(&mut paint)?;
        range(text,context_index,context_count)?;
        let paint = paint_native(paint,true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_text_run(self.native_canvas(),text.as_ptr(),text.len() as i32,index,count,
                context_index,context_count,x,y,if rtl { 5 } else { 4 },paint.as_ptr(),
                measured.map_or(std::ptr::null_mut(),|measured| measured.native_measured_text()));
        })?;
        Ok(())
    }
    /// Original text-on-path char[] checks; String's empty early return belongs
    /// to its folded caller, not a global suppression of actual char[] draws.
    /// position is the original [hOffset,vOffset], not a Path transform.
    /// # Safety
    /// Actual UTF16/Path/Canvas/Paint objects remain valid through mature shaping.
    unsafe fn draw_text_on_path(&self,text:Option<&[u16]>,index:i32,count:i32,
        path:Option<&mut crate::native_graphics_path::Path>,position:[f32;2],mut paint:Option<&mut Paint>)
        -> Result<(),CallbackFailure> {
        let [x,y]=position;
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if index<0 || index.wrapping_add(count)>text.len() as i32 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
        self.check_paint_software(&mut paint)?;
        let text = range(text,index,count)?;
        let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bidi = crate::native_graphics_paint::bidi_flags(paint.as_native_handle());
        let paint = paint_native(Some(paint),true)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_text_on_path(self.native_canvas(),text.as_ptr(),count,path,x,y,bidi,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Deprecated positioned text calls the same virtual drawText once per
    /// UTF16 code unit. It neither combines code units nor reshapes the string.
    /// Negative count's original empty loop is preserved; array bounds needed
    /// for each positive iteration are checked before synchronous native use.
    /// # Safety
    /// Same Canvas/Paint and actual UTF16/position storage survive every draw.
    unsafe fn draw_pos_text(&self,text:Option<&[u16]>,index:i32,count:i32,
        positions:Option<&[f32]>,mut paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
        if index<0 { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        let text=text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if index.wrapping_add(count)>text.len() as i32 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        let positions=positions.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if count.wrapping_mul(2)>positions.len() as i32 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        for i in 0..count {
            let x=positions.get((i as usize)*2).copied().ok_or_else(
                || native_throwable_sdk::array_index_out_of_bounds_message(None))?;
            let y=positions.get((i as usize)*2+1).copied().ok_or_else(
                || native_throwable_sdk::array_index_out_of_bounds_message(None))?;
            if let Some(paint)=paint.as_mut() {
                self.draw_text(Some(text),index.wrapping_add(i),1,x,y,Some(paint))?;
            } else {
                self.draw_text(Some(text),index.wrapping_add(i),1,x,y,None)?;
            }
        }
        Ok(())
    }
    /// Original String text-on-path has a legitimate empty early return before
    /// Path/Paint/Shader access; char[] with count zero does not use this guard.
    /// # Safety
    /// Actual string storage and Canvas/Paint/Path remain retained through draw.
    unsafe fn draw_string_on_path(&self,text:Option<&[u16]>,
        path:Option<&mut crate::native_graphics_path::Path>,x:f32,y:f32,paint:Option<&mut Paint>)
        ->Result<(),CallbackFailure>{
        let text=text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if text.is_empty() { return Ok(()); }
        self.draw_text_on_path(Some(text),0,text.len() as i32,path,[x,y],paint)
    }
    /// Original MeasuredText overload reads actual characters, then Paint, then
    /// the same measured native allocation. It is not the char[] overload's
    /// Java range guard. Original valid-range callers pass directly to Minikin;
    /// a char[]-overload IndexOutOfBounds exception must not be invented here.
    /// range/context hold their original [start,end] values, position [x,y].
    /// # Safety
    /// The actual MeasuredText/Canvas/Paint and its minikin allocation survive.
    /// Both nonnegative start/end intervals and their context are within this
    /// same fixed-length character array, as required by original native draw.
    unsafe fn draw_measured_text_run(&self,measured:Option<&dyn CanvasMeasuredText>,
        text_range:[i32;2],context:[i32;2],position:[f32;2],rtl:bool,
        paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
        let [start,end]=text_range; let [context_start,context_end]=context; let [x,y]=position;
        let measured=measured.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        measured.with_characters(&mut |text| {
            let paint = crate::native_graphics_paint::borrow_native(paint.as_borrowed_native_handle())?;
            let native_measured = measured.native_measured_text();
            let count=end.wrapping_sub(start);
            let context_count=context_end.wrapping_sub(context_start);
            self.with_paint_pixels(&paint, &mut || {
                native_graphics_canvas_draw_text_run(self.native_canvas(),text.as_ptr(),text.len() as i32,
                    start,count,context_start,context_count,x,y,if rtl{5}else{4},
                    paint.as_ptr(),native_measured);
            })?;
            Ok(())
        })?;
        // The original JNI array-element borrow is already released before the
        // failure's owner/source readout or any subsequent caller callback.
        Ok(())
    }
}
impl BaseCanvas for Canvas {
    fn raster_bitmap(&self) -> Option<CanvasBitmap> { self.bitmap() }
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, inputs: &[CanvasBitmap]) {
        if let Some(subclass) = &self.subclass {
            subclass.retain_bitmap_inputs(inputs);
        }
    }
    fn native_canvas(&self) -> *mut c_void { self.native_handle() }
    fn hardware_accelerated(&self) -> bool { false }
    fn canvas_density(&self) -> i32 { self.density() }
    fn canvas_screen_density(&self) -> i32 { self.screen_density() }
    fn on_hardware_feature_in_software(&self) -> Result<bool,CallbackFailure> { self.on_hw_feature_in_sw_mode() }
}
fn iae(message:&str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn npe(message:&str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.to_utf16_vec()))
}
unsafe fn paint_native<'a>(paint:Option<&'a mut Paint>,required:bool)
    -> Result<crate::native_graphics_paint::NativePaintBorrow<'a>,CallbackFailure> {
    let handle = paint.map_or(std::ptr::null(), |paint| paint.as_borrowed_native_handle());
    if required && handle.is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    crate::native_graphics_paint::borrow_native(handle)
}
fn range<T>(values:&[T],offset:i32,count:i32) -> Result<&[T],CallbackFailure> {
    if (offset|count)<0 || offset.wrapping_add(count)>values.len() as i32 {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
    values.get(offset as usize..(offset as usize).saturating_add(count as usize))
        .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
extern "C" {
    // ABI-INTEROP: CanvasJNI::drawColor
    fn native_graphics_canvas_draw_color(canvas:*mut c_void,color:u32,mode:i32);
    // ABI-INTEROP: CanvasJNI::drawPaint
    fn native_graphics_canvas_draw_paint(canvas:*mut c_void,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawPoint
    fn native_graphics_canvas_draw_point(canvas:*mut c_void,x:f32,y:f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawPoints
    fn native_graphics_canvas_draw_points(canvas:*mut c_void,points:*const f32,count:i32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawLine
    fn native_graphics_canvas_draw_line(canvas:*mut c_void,endpoints:*const f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawLines
    fn native_graphics_canvas_draw_lines(canvas:*mut c_void,points:*const f32,count:i32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawRect
    fn native_graphics_canvas_draw_rect(canvas:*mut c_void,rect:*const f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawOval
    fn native_graphics_canvas_draw_oval(canvas:*mut c_void,rect:*const f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawCircle
    fn native_graphics_canvas_draw_circle(canvas:*mut c_void,x:f32,y:f32,radius:f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawArc
    fn native_graphics_canvas_draw_arc(canvas:*mut c_void,rect:*const f32,start:f32,sweep:f32,center:bool,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawRoundRect
    fn native_graphics_canvas_draw_round_rect(canvas:*mut c_void,rect:*const f32,x:f32,y:f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawDoubleRoundRectXY
    fn native_graphics_canvas_draw_double_round_rect(canvas:*mut c_void,outer:*const f32,outer_radii:*const f32,
        inner:*const f32,inner_radii:*const f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawDoubleRoundRectRadii
    fn native_graphics_canvas_draw_double_round_rect_radii(canvas:*mut c_void,outer:*const f32,outer_radii:*const f32,
        inner:*const f32,inner_radii:*const f32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawPath
    fn native_graphics_canvas_draw_path(canvas:*mut c_void,path:*const c_void,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawRegion
    fn native_graphics_canvas_draw_region(canvas:*mut c_void,region:*const c_void,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawColorLong
    fn native_graphics_canvas_draw_color_long(canvas:*mut c_void,color:*const f32,space:*const c_void,mode:i32);
    // ABI-INTEROP: CanvasJNI::drawBitmap
    fn native_graphics_canvas_draw_bitmap(canvas:*mut c_void,peer:*mut c_void,x:f32,y:f32,paint:*const c_void,
        density:i32,screen_density:i32,source_density:i32);
    // ABI-INTEROP: CanvasJNI::drawBitmapMatrix
    fn native_graphics_canvas_draw_bitmap_matrix(canvas:*mut c_void,peer:*mut c_void,matrix:usize,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawBitmapRect
    fn native_graphics_canvas_draw_bitmap_rect(canvas:*mut c_void,peer:*mut c_void,source:*const f32,destination:*const f32,
        paint:*const c_void,screen_density:i32,source_density:i32);
    // ABI-INTEROP: CanvasJNI::drawNinePatch
    fn native_graphics_canvas_draw_nine_patch(canvas:*mut c_void,peer:*mut c_void,chunk:*const c_void,bounds:*const f32,
        paint:*const c_void,density:i32,source_density:i32);
    // ABI-INTEROP: CanvasJNI::punchHole
    fn native_graphics_canvas_punch_hole(canvas:*mut c_void,bounds:*const f32,x:f32,y:f32,alpha:f32);
    // ABI-INTEROP: CanvasJNI::drawBitmapArray
    fn native_graphics_canvas_draw_bitmap_colors(canvas:*mut c_void,colors:*const u32,length:usize,offset:i32,stride:i32,
        x:f32,y:f32,width:i32,height:i32,alpha:bool,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawBitmapMesh
    fn native_graphics_canvas_draw_bitmap_mesh(canvas:*mut c_void,peer:*mut c_void,width:i32,height:i32,
        vertices:*const f32,colors:*const u32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawVertices
    fn native_graphics_canvas_draw_vertices(canvas:*mut c_void,mode:i32,count:i32,vertices:*const f32,
        textures:*const f32,colors:*const u32,indices:*const u16,index_count:i32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawMesh
    fn native_graphics_canvas_draw_mesh(canvas:*mut c_void,mesh:*mut c_void,mode:i32,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawGlyphs
    fn native_graphics_canvas_draw_glyphs(canvas:*mut c_void,ids:*const i32,positions:*const f32,count:i32,
        font:*const c_void,paint:*const c_void);
    // ABI-INTEROP: CanvasJNI::drawTextRunChars
    fn native_graphics_canvas_draw_text_run(canvas:*mut c_void,text:*const u16,length:i32,index:i32,count:i32,
        context_index:i32,context_count:i32,x:f32,y:f32,bidi:i32,paint:*const c_void,measured:*mut c_void);
    // ABI-INTEROP: CanvasJNI::drawTextOnPathChars
    fn native_graphics_canvas_draw_text_on_path(canvas:*mut c_void,text:*const u16,count:i32,path:*const c_void,
        x:f32,y:f32,bidi:i32,paint:*const c_void);
}
