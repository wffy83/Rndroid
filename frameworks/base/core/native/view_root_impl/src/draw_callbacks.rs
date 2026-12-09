// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root DrawCallbacks on the actual root Canvas, including the live
//! reverse WindowCallbacks list after the real accessibility manager gate.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_view::RecordingCanvas;

impl crate::native_threaded_renderer::DrawCallbacks for ViewRootImpl {
    unsafe fn on_pre_draw(&self, canvas: &RecordingCanvas) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_scroll_y != 0
            && self.fields.lock().unwrap_or_else(|e| e.into_inner()).hardware_y_offset != 0
            && self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_opaque() {
            canvas.draw_color(0xff00_0000)?;
        }
        let x = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hardware_x_offset;
        let y = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hardware_y_offset;
        canvas.translate(x.wrapping_neg() as f32, y.wrapping_neg() as f32);
        Ok(())
    }
    unsafe fn on_post_draw(&self, canvas: &RecordingCanvas) -> Result<(), CallbackFailure> {
        self.draw_accessibility_focused_drawable_if_needed(&crate::native_view::DrawingCanvas::Recording(canvas))?;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_mt_renderer {
            let count = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_callbacks.len();
            for index in (0..count).rev() {
                let callback = {
                    let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.window_callbacks.get(index).cloned().ok_or(fields.window_callbacks.len())
                }.map_err(|size| native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("Index {index} out of bounds for length {size}").to_utf16_vec())))?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                callback.on_post_draw(canvas)?;
            }
        }
        Ok(())
    }
}
impl ViewRootImpl {
    pub(super) unsafe fn draw_accessibility_focused_drawable_if_needed(&self, _canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Result<(), CallbackFailure> {
        let info = self.attach_info.get().expect("original AttachInfo assigned");
        let rect = info.fields.lock().unwrap_or_else(|e| e.into_inner()).tmp_inval_rect.clone();
        let mut bounds = *rect.lock().unwrap_or_else(|e| e.into_inner());
        let focused = self.get_accessibility_focused_rect(&mut bounds)?;
        *rect.lock().unwrap_or_else(|e| e.into_inner()) = bounds;
        if focused {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Root actual accessibility focus Drawable theme/query/draw")));
        }
        let drawable = info.fields.lock().unwrap_or_else(|e| e.into_inner()).accessibility_focus_drawable.clone();
        if let Some(drawable) = drawable {
            let handle = drawable.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
            crate::native_graphics_drawable::borrow_instance(handle).set_bounds(crate::native_graphics_drawable::Rect {
                left: 0, top: 0, right: 0, bottom: 0 })?;
        }
        Ok(())
    }
}
