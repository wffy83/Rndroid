// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Decor's real setFrame/onLayout overrides over the same FrameLayout/View.
use super::*;
fn rectangle(values: [i32; 4]) -> crate::native_graphics_drawable::Rect {
    crate::native_graphics_drawable::Rect { left: values[0], top: values[1], right: values[2], bottom: values[3] }
}
impl DecorView {
    pub(super) unsafe fn set_decor_frame(&self, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<bool, CallbackFailure> {
        let changed = self.view().set_frame_super(self, left, top, right, bottom)?;
        if changed {
            let scroll = self.view().scroll();
            let bounds = self.view().bounds();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_bounds = [scroll[0], scroll[1],
                scroll[0].wrapping_add(bounds[2].wrapping_sub(bounds[0])),
                scroll[1].wrapping_add(bounds[3].wrapping_sub(bounds[1]))];
            if let Some(foreground) = self.view().foreground() {
                let bounds = {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    let offsets = fields.frame_offsets;
                    fields.drawing_bounds[0] = fields.drawing_bounds[0].wrapping_add(offsets[0]);
                    fields.drawing_bounds[1] = fields.drawing_bounds[1].wrapping_add(offsets[1]);
                    fields.drawing_bounds[2] = fields.drawing_bounds[2].wrapping_sub(offsets[2]);
                    fields.drawing_bounds[3] = fields.drawing_bounds[3].wrapping_sub(offsets[3]);
                    fields.drawing_bounds
                };
                crate::native_graphics_drawable::borrow_instance(drawable_handle(&foreground)).set_bounds(rectangle(bounds))?;
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                let padding = fields.frame_padding;
                // Frame offsets and padding remain live same final Rect members
                // after a reentrant Drawable callback, not pre-call snapshots.
                let offsets = fields.frame_offsets;
                fields.drawing_bounds[0] = fields.drawing_bounds[0].wrapping_add(padding[0].wrapping_sub(offsets[0]));
                fields.drawing_bounds[1] = fields.drawing_bounds[1].wrapping_add(padding[1].wrapping_sub(offsets[1]));
                fields.drawing_bounds[2] = fields.drawing_bounds[2].wrapping_sub(padding[2].wrapping_sub(offsets[2]));
                fields.drawing_bounds[3] = fields.drawing_bounds[3].wrapping_sub(padding[3].wrapping_sub(offsets[3]));
            }
            // Explicit View superclass getter, not Decor's original-background facade.
            if let Some(background) = self.view().background() {
                let bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_bounds;
                crate::native_graphics_drawable::borrow_instance(drawable_handle(&background)).set_bounds(rectangle(bounds))?;
            }
            // Original SWEEP_OPEN_MENU is a static final false, not a Native gate.
        }
        Ok(changed)
    }
    pub(super) unsafe fn layout_decor(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        self.frame.layout_children(left, top, right, bottom, false)?;
        let vertical = self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_vertical_insets;
        if vertical && self.fields.lock().unwrap_or_else(|e| e.into_inner()).floating_insets[1] != 0 {
            return Err(unpaired("Decor offsetTopAndBottom same RenderNode/parent damage"));
        }
        let horizontal = self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_horizontal_insets;
        if horizontal && self.fields.lock().unwrap_or_else(|e| e.into_inner()).floating_insets[0] != 0 {
            return Err(unpaired("Decor offsetLeftAndRight same RenderNode/parent damage"));
        }
        self.update_elevation()?;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).allow_update_elevation = true;
        if changed && self.fields.lock().unwrap_or_else(|e| e.into_inner()).draw_legacy_navigation_bar_background {
            return Err(unpaired("Decor same Root.requestInvalidateRootRenderNode"));
        }
        Ok(())
    }
}
