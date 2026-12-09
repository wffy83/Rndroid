// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original traversal-owned SurfaceChangedCallback list and surface preparation.
//! A callback executes outside storage borrows, on the same UI owner and source.
use super::*;
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
impl ViewRootImpl {
    pub(super) unsafe fn reset_scroll_for_destroyed_surface(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.last_scrolled_focus = None;
            fields.scroll_y = 0; fields.cur_scroll_y = 0;
        }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view {
            let view = view.rooted()?;
            let allocation = view.allocation()?;
            if let Some(taker) = allocation.root_surface_taker() {
                let scroll = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cur_scroll_y;
                taker.on_root_view_scroll_y_changed(scroll)?;
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pan_scroll = None;
        Ok(())
    }
    pub(super) unsafe fn notify_surface_state(&self, state: i32) -> Result<(), CallbackFailure> {
        let mut index = 0;
        while index < self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_changed_callbacks.len() {
            let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .surface_changed_callbacks.get(index).cloned()
                .ok_or_else(|| unpaired("Root live SurfaceChangedCallback list bounds"))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match state {
                0 => callback.surface_created(&self.transaction)?,
                1 => callback.surface_replaced(&self.transaction)?,
                2 => callback.surface_destroyed()?,
                _ => unreachable!("original three surface notifications"),
            }
            index += 1;
        }
        Ok(())
    }
    pub(super) unsafe fn notify_draw_started(&self, wm_sync: bool) -> Result<(), CallbackFailure> {
        let mut index = 0;
        while index < self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_changed_callbacks.len() {
            let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .surface_changed_callbacks.get(index).cloned()
                .ok_or_else(|| unpaired("Root live SurfaceChangedCallback list bounds"))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            callback.vri_draw_started(wm_sync)?;
            index += 1;
        }
        Ok(())
    }
    pub(super) unsafe fn update_caption_insets(&self) -> Result<bool, CallbackFailure> {
        if crate::native_view_root_impl::caption_on_shell()? { return Ok(false); }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let Some(view) = view else { return Ok(false); };
        let height = view.rooted()?.allocation()?.decor_caption_insets_height()?;
        let Some(height) = height else { return Ok(false); };
        let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame;
        let caption = if height != 0 { crate::native_rect::Rect { left: frame.left, top: frame.top,
            right: frame.right, bottom: frame.top.wrapping_add(height) } } else { crate::native_rect::Rect::default() };
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.caption_insets == caption { return Ok(false); }
        fields.caption_insets = caption;
        Ok(true)
    }
    pub(super) unsafe fn update_surface_opacity(&self, params: &WindowAttributes,
        drag_resizing: bool, force_update: bool) -> Result<(), CallbackFailure> {
        let insets = *params.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut opaque = !crate::native_graphics_pixel_format::format_has_alpha(params.format.load(Ordering::Relaxed))
            && insets.left == 0 && insets.top == 0 && insets.right == 0 && insets.bottom == 0 && !drag_resizing;
        if !force_update && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_surface_opaque == opaque {
            return Ok(());
        }
        let renderer = self.current_renderer();
        if let Some(renderer) = renderer.filter(|renderer| renderer.renderer_owns_surface_control_opacity()) {
            opaque = renderer.set_surface_control_opaque(opaque)?;
        } else {
            self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_opaque(&self.surface_control, opaque)?.apply();
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_surface_opaque = opaque;
        Ok(())
    }
    pub(super) unsafe fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        if !self.surface_control.is_valid() { return Ok(()); }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds_layer.is_some() {
            return Err(unpaired("Root existing bounds-layer crop/reparent actual producer"));
        }
        Ok(())
    }
}
