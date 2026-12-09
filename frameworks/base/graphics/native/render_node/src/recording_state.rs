// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canvas superclass state methods on the SAME RecordingCanvas peer.
//! Hardware overrides stay in RecordingCanvas; inherited stack/matrix/clip
//! and DrawFilter fields keep their original instance and shared HWUI owner.
use super::RecordingCanvas;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_matrix_client::Matrix;
use crate::native_canvas::{compatibility, BaseCanvas, DrawFilter};
use std::{ffi::c_void,sync::Arc};
impl RecordingCanvas {
    /// Original inherited Canvas.save_flags; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn save_flags(&self, flags: i32) -> i32 { native_graphics_canvas_save(self.native_handle(), flags) }
    /// Original inherited Canvas.save_count; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn save_count(&self) -> i32 { native_graphics_canvas_save_count(self.native_handle()) }
    /// Original inherited Canvas.save_layer; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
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
    /// Original inherited Canvas.save_layer_alpha; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn save_layer_alpha(&self, bounds: Option<[f32; 4]>, alpha: i32, flags: i32)
        -> Result<i32, CallbackFailure> {
        let bounds = match bounds { Some(bounds) => bounds, None => {
            let mut clip = [0; 4]; self.get_clip_bounds(&mut clip)?; clip.map(|v| v as f32)
        }};
        compatibility::check_layer_flags(flags)?;
        let count = native_graphics_canvas_save_layer_alpha(self.native_handle(), bounds.as_ptr(), alpha.clamp(0, 255));
        Ok(count)
    }
    /// Original inherited Canvas.save_unclipped_layer; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn save_unclipped_layer(&self, bounds: [i32; 4]) -> i32 {
        native_graphics_canvas_save_unclipped_layer(self.native_handle(), bounds.as_ptr())
    }
    /// Original inherited Canvas.restore_unclipped_layer; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn restore_unclipped_layer(&self, count: i32, paint: Option<&mut crate::native_graphics_paint::Paint>) -> Result<(), CallbackFailure> {
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint=crate::native_graphics_paint::borrow_native(paint.as_native_handle())?;
        self.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_restore_unclipped_layer(self.native_handle(), count, paint.as_ptr());
        })?;
        Ok(())
    }
    /// Original inherited Canvas.get_matrix; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn get_matrix(&self) -> Result<Matrix, CallbackFailure> {
        let mut matrix = Matrix::new(); self.get_matrix_into(Some(&mut matrix))?; Ok(matrix)
    }
    /// Original inherited Canvas.concat; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn concat(&self, matrix: Option<&mut Matrix>) -> Result<(), CallbackFailure> {
        if let Some(matrix) = matrix { native_graphics_canvas_concat(self.native_handle(), matrix.native_handle_for_render_node()); }
        Ok(())
    }
    /// Original inherited Canvas.rotate; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn rotate(&self, degrees: f32) {
        if degrees != 0.0 { native_graphics_canvas_rotate(self.native_handle(), degrees); }
    }
    /// Original inherited Canvas.rotate_pivot; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn rotate_pivot(&self, degrees: f32, x: f32, y: f32) {
        if degrees == 0.0 { return; } self.translate(x, y); self.rotate(degrees); self.translate(-x, -y);
    }
    /// Original inherited Canvas.scale_pivot; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn scale_pivot(&self, x: f32, y: f32, px: f32, py: f32) {
        if x == 1.0 && y == 1.0 { return; } self.translate(px, py); self.scale(x, y); self.translate(-px, -py);
    }
    /// Original inherited Canvas.skew; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn skew(&self, x: f32, y: f32) {
        if x != 0.0 || y != 0.0 { native_graphics_canvas_skew(self.native_handle(), x, y); }
    }
    /// Original inherited Canvas.clip_rect_op; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn clip_rect_op(&self, rect: [f32; 4], op: i32) -> Result<bool, CallbackFailure> {
        compatibility::check_clip_op(op)?;
        let value = native_graphics_canvas_clip_rect(self.native_handle(), rect.as_ptr(), op);
        Ok(value)
    }
    /// Original inherited Canvas.clip_path; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn clip_path(&self,path:Option<&mut crate::native_graphics_path::Path>,op:i32)
        -> Result<bool,CallbackFailure> {
        compatibility::check_clip_op(op)?;
        let path=path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let result=native_graphics_canvas_clip_path(self.native_handle(),path,op);
        Ok(result)
    }
    /// Original inherited Canvas.quick_reject_path; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn quick_reject_path(&self,path:Option<&mut crate::native_graphics_path::Path>)
        -> Result<bool,CallbackFailure> {
        let path=path.ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_native_handle();
        let result=native_graphics_canvas_quick_reject_path(self.native_handle(),path);
        Ok(result)
    }
    /// Original inherited Canvas.draw_color_mode; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn draw_color_mode(&self, color: u32, mode: i32) -> Result<(), CallbackFailure> {
        native_graphics_canvas_draw_color(self.native_handle(), color, mode); Ok(())
    }
    /// Original inherited Canvas.get_matrix_into; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn get_matrix_into(&self, matrix:Option<&mut Matrix>)->Result<(),CallbackFailure>{
        let matrix=matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_graphics_canvas_get_matrix(self.native_handle(),matrix.native_handle_for_render_node());
        Ok(())
    }
    /// Original inherited Canvas.set_matrix; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn set_matrix(&self,matrix:Option<&mut Matrix>)->Result<(),CallbackFailure>{
        native_graphics_canvas_set_matrix(self.native_handle(),matrix.map_or(0,Matrix::native_handle_for_render_node));
        Ok(())
    }
    /// Original inherited Canvas.clip_region on this same object.
    pub fn clip_region(&self)->bool { false }
    /// Original inherited Canvas.draw_filter on this same object.
    pub fn draw_filter(&self)->Option<Arc<DrawFilter>> { self.fields.lock().unwrap().filter.clone() }
    /// Original inherited Canvas.set_draw_filter; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    pub unsafe fn set_draw_filter(&self,filter:Option<Arc<DrawFilter>>) {
        let raw=filter.as_ref().map_or(std::ptr::null_mut(),|filter|filter.native_handle());
        let retired=std::mem::replace(&mut self.fields.lock().unwrap().filter,filter);
        native_graphics_canvas_set_filter(self.native_handle(),raw);
        drop(retired);
    }
    /// Original inherited Canvas.draw_picture_in_rect; the same actual recording peer and fields.
    /// # Safety
    /// The caller retains and serializes the original Canvas and borrowed parameters.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn draw_picture_in_rect(&self,picture:Option<&crate::native_picture::Picture>,bounds:Option<[f32;4]>)
        ->Result<(),CallbackFailure>{
        self.save();
        let bounds=bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.translate(bounds[0],bounds[1]);
        let picture=picture.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if picture.width()?>0 && picture.height()?>0 {
            self.scale((bounds[2]-bounds[0])/picture.width()? as f32,
                       (bounds[3]-bounds[1])/picture.height()? as f32);
        }
        self.draw_picture(Some(picture))?;
        self.restore()
    }

}
extern "C" {
    // ABI-INTEROP: CanvasJNI::save
    fn native_graphics_canvas_save(canvas: *mut c_void, flags: i32) -> i32;
    // ABI-INTEROP: CanvasJNI::getSaveCount
    fn native_graphics_canvas_save_count(canvas: *mut c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::saveLayer
    fn native_graphics_canvas_save_layer(canvas: *mut c_void, rect: *const f32, paint: *const c_void) -> i32;
    // ABI-INTEROP: CanvasJNI::saveLayerAlpha
    fn native_graphics_canvas_save_layer_alpha(canvas: *mut c_void, rect: *const f32, alpha: i32) -> i32;
    // ABI-INTEROP: CanvasJNI::saveUnclippedLayer
    fn native_graphics_canvas_save_unclipped_layer(canvas: *mut c_void, rect: *const i32) -> i32;
    // ABI-INTEROP: CanvasJNI::restoreUnclippedLayer
    fn native_graphics_canvas_restore_unclipped_layer(canvas: *mut c_void, count: i32, paint: *const c_void);
    // ABI-INTEROP: CanvasJNI::concat
    fn native_graphics_canvas_concat(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::rotate
    fn native_graphics_canvas_rotate(canvas: *mut c_void, degrees: f32);
    // ABI-INTEROP: CanvasJNI::skew
    fn native_graphics_canvas_skew(canvas: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: CanvasJNI::clipRect
    fn native_graphics_canvas_clip_rect(canvas: *mut c_void, rect: *const f32, op: i32) -> bool;
    // ABI-INTEROP: CanvasJNI::clipPath
    fn native_graphics_canvas_clip_path(canvas:*mut c_void,path:*const c_void,op:i32)->bool;
    // ABI-INTEROP: CanvasJNI::quickRejectPath
    fn native_graphics_canvas_quick_reject_path(canvas:*mut c_void,path:*const c_void)->bool;
    // ABI-INTEROP: CanvasJNI::drawColor
    fn native_graphics_canvas_draw_color(canvas: *mut c_void, color: u32, mode: i32);
    // ABI-INTEROP: CanvasJNI::getMatrix
    fn native_graphics_canvas_get_matrix(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::setMatrix
    fn native_graphics_canvas_set_matrix(canvas: *mut c_void, matrix: usize);
    // ABI-INTEROP: CanvasJNI::setPaintFilter
    fn native_graphics_canvas_set_filter(canvas:*mut c_void,filter:*mut c_void);
}
