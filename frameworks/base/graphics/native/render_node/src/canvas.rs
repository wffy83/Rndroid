// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Canvas process-state projection for its RecordingCanvas subclass.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_canvas::BaseCanvas;
pub use crate::native_canvas::compatibility::set_compatibility_version;
pub(super) fn compatibility_restore() -> bool { crate::native_canvas::compatibility::restore() }

/// A borrowed original Canvas argument. The two variants refer to existing
/// raster/subclass or hardware allocations; this value creates no Canvas/device.
pub enum DrawingCanvas<'a> {
    /// Same actual raster Canvas, including its original Compatible/Picture subtype.
    Raster(&'a crate::native_canvas::Canvas),
    /// Same original hardware RecordingCanvas, never a software stand-in.
    Recording(&'a super::RecordingCanvas),
}

/// Synchronous use of an original raster or hardware SDK Canvas argument.
pub enum DrawingCanvasLease<'a> {
    /// Same raster allocation plus its existing enclosing Surface/Picture, when present.
    Raster(crate::native_canvas::sdk_owner::DrawingCanvasAccess<'a>),
    /// Same pooled hardware allocation and live-node alias cell.
    Recording(super::recording_canvas::RecordingDraw),
}
impl<'a> DrawingCanvasLease<'a> {
    /// The caller's actual original argument remains borrowed throughout this call.
    /// # Safety
    /// reference is an original paired Canvas API object, not a raw HWUI peer.
    pub unsafe fn from_sdk_reference(reference: &'a native_application_abi::Reference)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        if let Some(canvas) = crate::native_canvas::sdk_owner::CanvasApiReference::from_borrowed(reference) {
            return canvas.drawing_access().map(Self::Raster);
        }
        if let Some(canvas) = super::RecordingCanvasReference::from_borrowed_sdk_reference(reference) {
            return canvas.begin_drawing().map(Self::Recording);
        }
        Err(native_handler_runtime::CallbackFailure::new(InvalidCanvasApiArgument))
    }
    /// Same actual object, kept owned by this local through draw/failure return.
    pub fn borrowed(&self) -> DrawingCanvas<'_> {
        match self { Self::Raster(canvas) => DrawingCanvas::Raster(canvas),
            Self::Recording(canvas) => DrawingCanvas::Recording(canvas) }
    }
}
#[derive(Debug)]
struct InvalidCanvasApiArgument;
impl std::fmt::Display for InvalidCanvasApiArgument {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Canvas argument is not its original raster/recording API object")
    }
}
impl std::error::Error for InvalidCanvasApiArgument {}
impl crate::native_canvas::BaseCanvas for DrawingCanvas<'_> {
    fn raster_bitmap(&self) -> Option<crate::native_canvas::CanvasBitmap> {
        match self { Self::Raster(canvas) => canvas.bitmap(), Self::Recording(_) => None }
    }
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, inputs: &[crate::native_canvas::CanvasBitmap]) {
        match self {
            Self::Raster(canvas) => canvas.retain_bitmap_inputs(inputs),
            Self::Recording(canvas) => canvas.retain_bitmap_inputs(inputs),
        }
    }
    fn native_canvas(&self) -> *mut std::ffi::c_void { self.native_handle() }
    fn hardware_accelerated(&self) -> bool { self.is_hardware_accelerated() }
    fn canvas_density(&self) -> i32 { match self {
        Self::Raster(c)=>crate::native_canvas::BaseCanvas::canvas_density(*c),
        Self::Recording(c)=>crate::native_canvas::BaseCanvas::canvas_density(*c),
    } }
    fn canvas_screen_density(&self) -> i32 { match self {
        Self::Raster(c)=>crate::native_canvas::BaseCanvas::canvas_screen_density(*c),
        Self::Recording(c)=>crate::native_canvas::BaseCanvas::canvas_screen_density(*c),
    } }
    fn on_hardware_feature_in_software(&self) -> Result<bool,native_handler_runtime::CallbackFailure> {
        match self {
            Self::Raster(c)=>crate::native_canvas::BaseCanvas::on_hardware_feature_in_software(*c),
            Self::Recording(c)=>crate::native_canvas::BaseCanvas::on_hardware_feature_in_software(*c),
        }
    }
    fn cannot_draw_bitmap(&self,bitmap:&crate::native_canvas::CanvasBitmap)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        match self {
            Self::Raster(c)=>crate::native_canvas::BaseCanvas::cannot_draw_bitmap(*c,bitmap),
            Self::Recording(c)=>crate::native_canvas::BaseCanvas::cannot_draw_bitmap(*c,bitmap),
        }
    }
}
impl DrawingCanvas<'_> {
    /// Original no-pivot Canvas rotation, on the actual subtype.
    /// # Safety
    /// Same live graphics owner and retained Canvas/source through RETURN.
    pub unsafe fn rotate(&self,degrees:f32){
        match self{Self::Raster(canvas)=>canvas.rotate(degrees),Self::Recording(canvas)=>canvas.rotate(degrees)}
    }

    /// Original pivot rotation of this same Canvas subtype.
    /// # Safety
    /// Same serialized live Canvas and current recording/source interval.
    pub unsafe fn rotate_pivot(&self,degrees:f32,x:f32,y:f32){
        match self{Self::Raster(canvas)=>canvas.rotate_pivot(degrees,x,y),Self::Recording(canvas)=>canvas.rotate_pivot(degrees,x,y)}
    }

    /// Original Canvas.getMatrix writes the same matrix via the actual Canvas subtype.
    /// # Safety
    /// Same serialized Canvas/Matrix and their sources through RETURN.
    pub unsafe fn get_matrix_into(&self, matrix: &mut crate::native_graphics_matrix_client::Matrix)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(canvas) => canvas.get_matrix_into(Some(matrix)),
            Self::Recording(canvas) => canvas.get_matrix_into(Some(matrix)) }
    }

    /// Original RectF overload, including software checks on both the RectF
    /// wrapper and its scalar superclass call. Native Paint is read last.
    /// # Safety
    /// Same Canvas/Paint and original caller's graphics serialization survive return.
    pub unsafe fn draw_round_rect_with_owner_paint(&self,bounds:Option<[f32;4]>,rx:f32,ry:f32,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        self.check_owner_paint_software(paint)?;
        let bounds=bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.check_owner_paint_software(paint)?;
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_round_rect(self.native_handle(),bounds.as_ptr(),rx,ry,paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original position Bitmap overload with its real density/screen-density
    /// behavior, not conversion into a source/destination rectangle call.
    /// # Safety
    /// Same original objects/Bitmap peer borrow and graphics serialization survive native return.
    pub unsafe fn draw_bitmap_with_owner_paint(&self,bitmap:Option<&crate::native_canvas::CanvasBitmap>,
        x:f32,y:f32,paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        use crate::native_canvas::BaseCanvas;
        let bitmap=bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_owner_paint_software(paint)?;
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        let density=bitmap.density();
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap(self.native_handle(),peer,x,y,
            paint.as_ptr(),self.canvas_density(),self.canvas_screen_density(),density))
    }
    /// Original drawBitmap(Bitmap, Matrix, Paint): no throwIfCannotDraw, the
    /// software Paint check, then the native matrix draw.
    /// # Safety
    /// Same actual Canvas/Bitmap/Matrix handle and borrowed Paint through return.
    pub unsafe fn draw_bitmap_matrix_with_owner_paint(&self,bitmap:Option<&crate::native_canvas::CanvasBitmap>,
        matrix:usize,paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_graphics_canvas_draw_bitmap_matrix(canvas:*mut std::ffi::c_void,
            peer:*mut std::ffi::c_void,matrix:usize,paint:*const std::ffi::c_void);}
        self.check_owner_paint_software(paint)?;
        let bitmap=bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap_matrix(self.native_handle(),peer,matrix,paint.as_ptr()))
    }
    /// Original APP callback argument. Retaining it keeps this SAME actual
    /// Canvas/alias source, not a pointer to this temporary DrawingCanvas enum.
    pub fn api_view(&self)
        -> Result<native_canvas_sdk_abi::Canvas, native_handler_runtime::CallbackFailure> {
        match self {
            Self::Raster(canvas) => canvas.api_view(),
            Self::Recording(canvas) => Ok(canvas.reference()?.api_view()),
        }
    }
    unsafe fn check_owner_paint_software(&self,paint:*const std::ffi::c_void)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        if !self.is_hardware_accelerated()&&!paint.is_null() {
            if let Some(shader)=crate::native_graphics_paint::shader(paint) {
                shader.check_software(&mut||crate::native_canvas::BaseCanvas::on_hardware_feature_in_software(self))?;
            }
        }
        Ok(())
    }
    /// Original Canvas.drawRect called by Drawable with the same original
    /// Paint object. The software Shader check precedes its actual native getter.
    /// # Safety
    /// Actual original Paint handle (not HWUI peer), Drawable/Canvas/source and
    /// caller serialization survive this full synchronous draw and error return.
    pub unsafe fn draw_rect_with_owner_paint(&self,l:f32,t:f32,r:f32,b:f32,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        self.check_owner_paint_software(paint)?;
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.draw_rect_with_native_paint(l,t,r,b,&peer)
    }
    /// Original Canvas.drawPaint on the actual raster or recording target.
    /// # Safety
    /// Same serialized Canvas and live Paint SDK owner throughout the draw.
    pub unsafe fn draw_paint_with_owner(&self, paint: *const std::ffi::c_void)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.check_owner_paint_software(paint)?;
        if paint.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let paint = crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&paint, &mut || native_graphics_canvas_draw_paint(self.native_handle(), paint.as_ptr()))?;
        Ok(())
    }
    /// Original Rect/RectF overload over the same Bitmap and Paint API objects.
    /// # Safety
    /// The original drawing serialization retains Canvas, Bitmap and nullable
    /// Paint through software checks, mature native drawing and failure return.
    pub unsafe fn draw_bitmap_rect_with_owner_paint(&self,
        bitmap:Option<&crate::native_canvas::CanvasBitmap>,source:Option<[f32;4]>,
        destination:Option<[f32;4]>,paint:*const std::ffi::c_void)
        ->Result<(),native_handler_runtime::CallbackFailure> {
        use crate::native_canvas::BaseCanvas;
        let destination=destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap=bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_owner_paint_software(paint)?;
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        let source=source.unwrap_or_else(||[0.,0.,bitmap.width() as f32,bitmap.height() as f32]);
        let density=bitmap.density();
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_bitmap_rect(
            self.native_handle(),peer,source.as_ptr(),destination.as_ptr(),paint.as_ptr(),
            self.canvas_screen_density(),density))
    }
    /// Original NinePatch(Canvas,Rect,Paint) with its same patch/Bitmap/paint.
    /// # Safety
    /// Original objects remain retained and graphics serialized through return.
    pub unsafe fn draw_patch_with_owner_paint(&self,patch:Option<&dyn crate::native_canvas::CanvasNinePatch>,
        bounds:Option<[f32;4]>,paint:*const std::ffi::c_void)
        ->Result<(),native_handler_runtime::CallbackFailure> {
        use crate::native_canvas::BaseCanvas;
        let patch=patch.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap=patch.bitmap().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.cannot_draw_bitmap(bitmap)?;
        self.check_owner_paint_software(paint)?;
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        let chunk=patch.native_chunk();
        let bounds=bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density=patch.density()?;
        self.with_bitmap_and_paint_pixels(bitmap, &paint, &mut |peer| native_graphics_canvas_draw_nine_patch(self.native_handle(),
            peer,chunk,bounds.as_ptr(),paint.as_ptr(),self.canvas_density(),density))
    }
    /// Original Canvas.drawCircle from Layout's SAME inherited TextPaint. No
    /// TextPaint guard/exclusive SDK borrow crosses software Shader/native draw.
    /// # Safety
    /// Same original owner Paint handle and all text/Canvas/code roots survive.
    pub unsafe fn draw_circle_with_owner_paint(&self,x:f32,y:f32,radius:f32,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        self.check_owner_paint_software(paint)?;
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&peer, &mut || native_graphics_canvas_draw_circle(self.native_handle(),x,y,radius,peer.as_ptr()))?;
        Ok(())
    }
    /// Original Canvas.drawOval(RectF, Paint) using the same owner Paint handle.
    /// # Safety
    /// Same serialized Canvas and live Paint owner survive native draw/failure return.
    pub unsafe fn draw_oval_with_owner_paint(&self,bounds:[f32;4],
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        self.check_owner_paint_software(paint)?;
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&peer, &mut || {
            native_graphics_canvas_draw_oval(self.native_handle(),bounds.as_ptr(),peer.as_ptr());
        })?;
        Ok(())
    }
    /// Original Canvas.drawLine(startX, startY, stopX, stopY, Paint) using the same owner Paint.
    /// # Safety
    /// Same serialized Canvas and live Paint owner survive native draw/failure return.
    pub unsafe fn draw_line_with_owner_paint(&self,endpoints:[f32;4],
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        self.check_owner_paint_software(paint)?;
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&peer, &mut || {
            native_graphics_canvas_draw_line(self.native_handle(),endpoints.as_ptr(),peer.as_ptr());
        })?;
        Ok(())
    }
    /// Original drawPath of Layout's same highlight/cursor Path and inherited
    /// TextPaint, with the original software/Path/native-Paint evaluation order.
    /// # Safety
    /// Same original API Paint handle, exclusive actual Path, Canvas and whole
    /// sources survive serial native draw/CF. No TextPaint guard spans this call.
    pub unsafe fn draw_path_with_owner_paint(&self,path:Option<&mut crate::native_graphics_path::Path>,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        self.draw_path_with_native_path(
            path.map_or(std::ptr::null_mut(),|path|path.as_native_handle()),paint)
    }
    /// Original final native Path field and SAME Paint API handle, borrowed
    /// outside both object field guards for Layout's live highlight-list draw.
    /// This is the same operation/body, not another Path/Canvas or copied Paint.
    /// # Safety
    /// Nullable path is the SAME live SkPath peer whose actual Path allocation
    /// is strongly retained for this call; its final native field is not moved,
    /// replaced or released. Paint is the SAME live API owner, NOT its peer.
    /// Original UI serialization and whole sources cover callbacks/native/CF.
    pub unsafe fn draw_path_with_native_path(&self,path:*mut std::ffi::c_void,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        self.check_owner_paint_software(paint)?;
        if path.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.with_paint_pixels(&peer, &mut || native_graphics_canvas_draw_path(self.native_handle(),path,peer.as_ptr()))?;
        Ok(())
    }
    /// Original Canvas.drawText from Layout's same actual TextPaint superclass;
    /// preserves software check → mBidiFlags → native Shader/filter refresh.
    /// # Safety
    /// Same original owner Paint handle and all text/Canvas/code roots survive.
    pub unsafe fn draw_text_with_owner_paint(&self,text:&[u16],x:f32,y:f32,
        paint:*const std::ffi::c_void)->Result<(),native_handler_runtime::CallbackFailure>{
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        self.check_owner_paint_software(paint)?;
        let bidi=crate::native_graphics_paint::bidi_flags(paint);
        let peer=crate::native_graphics_paint::borrow_native(paint)?;
        self.draw_text_with_native_paint(text,x,y,bidi,&peer)
    }
    /// Original virtual isHardwareAccelerated.
    pub fn is_hardware_accelerated(&self) -> bool { matches!(self, Self::Recording(_)) }
    /// Borrow the SAME mature peer; the original object/source lives through return.
    pub fn native_handle(&self) -> *mut std::ffi::c_void {
        match self { Self::Raster(c) => c.native_handle(), Self::Recording(c) => c.native_handle() }
    }
    /// Original RecordingCanvas.mNode only exists on that actual subtype.
    pub fn node(&self) -> Option<super::RenderNode> {
        match self { Self::Raster(_) => None, Self::Recording(c) => c.node() }
    }
    /// Original Canvas save.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn save(&self) -> i32 { match self { Self::Raster(c) => c.save(), Self::Recording(c) => c.save() } }
    /// Original internal save(CLIP_SAVE_FLAG).
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn save_clip(&self) -> i32 { match self { Self::Raster(c) => c.save_flags(2), Self::Recording(c) => c.save_clip() } }
    /// Original raster/hardware restore compatibility behavior.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn restore(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.restore(), Self::Recording(c) => c.restore() }
    }
    /// Original restoreToCount.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn restore_to_count(&self, count: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.restore_to_count(count), Self::Recording(c) => c.restore_to_count(count) }
    }
    /// Original current device translation.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn translate(&self, x: f32, y: f32) {
        match self { Self::Raster(c) => c.translate(x,y), Self::Recording(c) => c.translate(x,y) }
    }
    /// Original current device scale.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn scale(&self, x: f32, y: f32) {
        match self { Self::Raster(c) => c.scale(x,y), Self::Recording(c) => c.scale(x,y) }
    }
    /// Original final pivot scale on this same actual software/hardware Canvas.
    /// # Safety
    /// Same original Canvas/source and graphics serialization through return.
    pub unsafe fn scale_pivot(&self,x:f32,y:f32,px:f32,py:f32){
        if x==1.0&&y==1.0{return;}
        self.translate(px,py);self.scale(x,y);self.translate(-px,-py);
    }
    /// Original Canvas.concat on the actual software/hardware peer.
    /// # Safety
    /// Same serialized Canvas and exclusively borrowed actual Matrix.
    pub unsafe fn concat(&self, matrix: Option<&mut crate::native_graphics_matrix_client::Matrix>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match self {
            Self::Raster(canvas) => canvas.concat(matrix),
            Self::Recording(canvas) => {
                if let Some(matrix) = matrix {
                    native_graphics_canvas_concat(canvas.native_handle(), matrix.native_handle_for_render_node());
                }
                Ok(())
            }
        }
    }
    /// Original nullable bounds / alpha clamp / save flags, same native layer.
    /// # Safety
    /// Same serialized Canvas/current recording interval through native return.
    pub unsafe fn save_layer_alpha(&self, bounds: Option<[f32;4]>, alpha: i32, flags: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        match self {
            Self::Raster(canvas) => canvas.save_layer_alpha(bounds, alpha, flags),
            Self::Recording(canvas) => {
                let bounds = match bounds {
                    Some(bounds) => bounds,
                    None => {
                        let mut clip = [0;4];
                        canvas.get_clip_bounds(&mut clip)?;
                        clip.map(|v| v as f32)
                    },
                };
                crate::native_canvas::compatibility::check_layer_flags(flags)?;
                let count = native_graphics_canvas_save_layer_alpha(canvas.native_handle(),
                    bounds.as_ptr(), alpha.clamp(0, 255));
                Ok(count)
            }
        }
    }
    /// Original saveLayer with null bounds/paint and the public default flags.
    /// # Safety
    /// The same live Canvas and serialized recording interval remain borrowed.
    pub unsafe fn save_empty_layer(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        match self {
            Self::Raster(canvas) => canvas.save_layer(None, None, 31),
            Self::Recording(canvas) => canvas.save_layer(None, None, 31),
        }
    }
    /// Original scalar saveLayer with the default flags and the same live Paint.
    /// # Safety
    /// Keep this Canvas and the owner Paint alive while Skia records the layer.
    pub unsafe fn save_layer_with_owner_paint(&self, bounds: [f32; 4], paint: *const std::ffi::c_void)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let paint = crate::native_graphics_paint::borrow_native(paint)?;
        let mut count = 0;
        self.with_paint_pixels(&paint, &mut || {
            count = native_graphics_canvas_save_layer(self.native_handle(), bounds.as_ptr(), paint.as_ptr());
        })?;
        Ok(count)
    }
    /// Original intersect/difference clip over the same Canvas and Path.
    /// # Safety
    /// Same serialized Canvas and exclusive Path borrow through native return.
    pub unsafe fn clip_path(&self, path: &mut crate::native_graphics_path::Path, difference: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let operation = if difference { 0 } else { 1 };
        match self {
            Self::Raster(canvas) => canvas.clip_path(Some(path), operation),
            Self::Recording(canvas) => canvas.clip_path(Some(path), operation),
        }
    }
    /// Original conservative current device quickReject.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn quick_reject(&self, l:f32,t:f32,r:f32,b:f32) -> bool {
        match self { Self::Raster(c) => c.quick_reject(l,t,r,b), Self::Recording(c) => c.quick_reject(l,t,r,b) }
    }
    /// Original actual current device clip.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn clip_rect(&self, l:f32,t:f32,r:f32,b:f32) -> bool {
        match self { Self::Raster(c) => c.clip_rect(l,t,r,b), Self::Recording(c) => c.clip_rect(l,t,r,b) }
    }
    /// Original current device clip bounds.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn get_clip_bounds(&self, output: &mut [i32;4]) -> Result<bool,native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.get_clip_bounds(output), Self::Recording(c) => c.get_clip_bounds(output) }
    }
    /// Canvas.enableZ has an empty raster body and Recording's actual override.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn enable_z(&self, enabled: bool) {
        match self { Self::Raster(c) => c.enable_z(enabled), Self::Recording(c) => c.enable_z(enabled) }
    }
    /// Original Canvas default color operation.
    /// # Safety
    /// Same serialized live Canvas/source interval.
    pub unsafe fn draw_color(&self, color:u32) -> Result<(),native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.draw_color(color), Self::Recording(c) => c.draw_color(color) }
    }
    /// Original same-Paint rect primitive used by the retained Drawable Paint.
    /// # Safety
    /// Original allocating Paint owner retains its actual peer through the call.
    pub unsafe fn draw_rect_with_native_paint(&self,l:f32,t:f32,r:f32,b:f32,paint:&crate::native_graphics_paint::NativePaintBorrow<'_>)
        -> Result<(),native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.draw_rect_with_native_paint(l,t,r,b,paint),
            Self::Recording(c) => c.draw_rect_with_native_paint(l,t,r,b,paint) }
    }
    /// Original same-Paint text primitive used by Layout/TextPaint.
    /// # Safety
    /// Original allocating Paint and text remain retained through this call.
    pub unsafe fn draw_text_with_native_paint(&self,text:&[u16],x:f32,y:f32,bidi:i32,paint:&crate::native_graphics_paint::NativePaintBorrow<'_>)
        -> Result<(),native_handler_runtime::CallbackFailure> {
        match self { Self::Raster(c) => c.draw_text_with_native_paint(text,x,y,bidi,paint),
            Self::Recording(c) => c.draw_text_with_native_paint(text,x,y,bidi,paint) }
    }
    /// Original raster Canvas.drawRenderNode rejects this operation; only actual
    /// RecordingCanvas uses the mature node renderer.
    /// # Safety
    /// Same Canvas and node/source retained through native call/failure return.
    pub unsafe fn draw_render_node(&self,node:Option<&super::RenderNode>)
        -> Result<(),native_handler_runtime::CallbackFailure> {
        match self { Self::Recording(c) => c.draw_render_node(node), Self::Raster(_) =>
            Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Software rendering doesn't support drawRenderNode".to_utf16_vec()))) }
    }
}

extern "C" {
    // ABI-INTEROP: CanvasJNI::drawRoundRect
    fn native_graphics_canvas_draw_round_rect(canvas:*mut std::ffi::c_void,bounds:*const f32,
        rx:f32,ry:f32,paint:*const std::ffi::c_void);
    // ABI-INTEROP: CanvasJNI::drawBitmap
    fn native_graphics_canvas_draw_bitmap(canvas:*mut std::ffi::c_void,bitmap:*mut std::ffi::c_void,
        x:f32,y:f32,paint:*const std::ffi::c_void,canvas_density:i32,screen_density:i32,bitmap_density:i32);
    // ABI-INTEROP: BaseCanvas.nDrawNinePatch
    fn native_graphics_canvas_draw_nine_patch(canvas:*mut std::ffi::c_void,
        bitmap:*mut std::ffi::c_void,chunk:*const std::ffi::c_void,bounds:*const f32,
        paint:*const std::ffi::c_void,canvas_density:i32,patch_density:i32);
    // ABI-INTEROP: BaseCanvas.nDrawBitmap (Rect/RectF overload)
    fn native_graphics_canvas_draw_bitmap_rect(canvas:*mut std::ffi::c_void,
        bitmap:*mut std::ffi::c_void,source:*const f32,destination:*const f32,
        paint:*const std::ffi::c_void,screen_density:i32,bitmap_density:i32);
}
extern "C" {
    // ABI-INTEROP: CanvasJNI::drawCircle
    fn native_graphics_canvas_draw_circle(canvas:*mut std::ffi::c_void,
        x:f32,y:f32,radius:f32,paint:*const std::ffi::c_void);
    // ABI-INTEROP: CanvasJNI::drawOval
    fn native_graphics_canvas_draw_oval(canvas:*mut std::ffi::c_void,
        rect:*const f32,paint:*const std::ffi::c_void);
    // ABI-INTEROP: CanvasJNI::drawLine
    fn native_graphics_canvas_draw_line(canvas:*mut std::ffi::c_void,
        endpoints:*const f32,paint:*const std::ffi::c_void);
    // ABI-INTEROP: CanvasJNI::drawPath
    fn native_graphics_canvas_draw_paint(canvas: *mut std::ffi::c_void, paint: *const std::ffi::c_void);
    fn native_graphics_canvas_draw_path(canvas:*mut std::ffi::c_void,
        path:*const std::ffi::c_void,paint:*const std::ffi::c_void);
    // ABI-INTEROP: CanvasJNI::concat
    fn native_graphics_canvas_concat(canvas: *mut std::ffi::c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::saveLayerAlpha
    fn native_graphics_canvas_save_layer_alpha(canvas: *mut std::ffi::c_void,
        bounds: *const f32, alpha: i32) -> i32;
    // ABI-INTEROP: CanvasJNI::saveLayer
    fn native_graphics_canvas_save_layer(canvas: *mut std::ffi::c_void,
        bounds: *const f32, paint: *const std::ffi::c_void) -> i32;
}

