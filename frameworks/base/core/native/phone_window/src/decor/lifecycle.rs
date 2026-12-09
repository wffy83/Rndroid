// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Decor's actual Window attach/detach overrides, preserving base-before-APP
//! and normal-only partial cleanup. No storage guard spans a virtual receiver.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DecorView, unpaired};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

pub(super) struct BackgroundBlurPreDraw {
    same: Weak<DecorView>,
    class_name: Vec<u16>,
}
impl BackgroundBlurPreDraw {
    pub(super) fn new(same: Weak<DecorView>) -> Self {
        Self { same, class_name: std::any::type_name::<Self>().to_utf16_vec() }
    }
}
impl crate::native_view_tree_observer::OnPreDrawListener for BackgroundBlurPreDraw {
    fn class_name(&self) -> &[u16] { &self.class_name }
    unsafe fn on_pre_draw(&self) -> Result<bool, CallbackFailure> {
        let _decor = self.same.upgrade().ok_or_else(|| unpaired("released background blur listener Decor"))?;
        // The selected real Theme radius=0 never registers this listener. Its
        // future positive blur producer must also supply this original body.
        Err(unpaired("Decor background blur pre-draw corner-radius update"))
    }
}

impl DecorView {
    pub(super) unsafe fn on_window_focus_changed(&self, has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.view().on_window_focus_changed_super(self, has_focus, read)?;
        if self.window()?.has_feature(0) && !has_focus {
            let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .phone_window_fields.upgrade().ok_or_else(|| unpaired("released PhoneWindow chord fields"))?;
            let chording = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .panel_chording_key != 0;
            if chording {
                unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.close_feature_panel(0))?; }
            }
        }
        let callback = self.window()?.callback()?;
        if let Some(callback) = callback {
            if !self.window()?.is_destroyed() && self.feature_id < 0 { callback.on_window_focus_changed(has_focus)?; }
        }
        // StandaloneActionMode inherits the empty base onWindowFocusChanged.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_action_mode.is_some() {
            return Err(unpaired("Decor actual floating ActionMode.onWindowFocusChanged"));
        }
        self.update_elevation()
    }
    pub(super) fn window(&self) -> Result<Arc<crate::native_window::Window>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade()
            .ok_or_else(|| unpaired("released original PhoneWindow"))
    }

    pub(super) unsafe fn on_attached_to_window(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group().on_attached_to_window_super(self, read)?;
        let callback = self.window()?.callback()?;
        if let Some(callback) = callback {
            if !self.window()?.is_destroyed() && self.feature_id < 0 { callback.on_attached_to_window()?; }
        }
        if self.feature_id == -1 { self.window()?.open_panels_after_restore()?; }
        let added = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_resize_callbacks_added;
        if !added {
            let root = self.view().get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let callback: Arc<dyn crate::native_view_root_impl::WindowCallbacks> = self.same.upgrade()
                .ok_or_else(|| unpaired("released attached Decor callback"))?;
            root.add_window_callbacks(Some(callback));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window_resize_callbacks_added = true;
        } else if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .backdrop_frame_renderer.is_some() {
            return Err(unpaired("BackdropFrameRenderer.onConfigurationChange"));
        }
        self.update_background_blur_radius()?;
        // Re-read the original live Root only AFTER the prior callback suffix.
        let root = self.view().get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.window()?.on_view_root_impl_set(&root)
    }

    unsafe fn update_background_blur_radius(&self) -> Result<(), CallbackFailure> {
        if self.view().get_view_root_impl()?.is_none() { return Ok(()); }
        let enabled = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cross_window_blur_enabled;
        let radius = if enabled {
            let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .phone_window_fields.upgrade().ok_or_else(|| unpaired("released PhoneWindow blur fields"))?;
            let translucent = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_translucent;
            if translucent { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .original_background_blur_radius } else { 0 }
        } else { 0 };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_blur_radius = radius;
        let blur = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_blur.clone();
        if blur.is_none() && radius > 0 { return Err(unpaired("ViewRootImpl.createBackgroundBlurDrawable")); }
        if blur.is_some() { return Err(unpaired("BackgroundBlurDrawable.setBlurRadius")); }
        Ok(())
    }

    pub(super) unsafe fn on_detached_from_window(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        // FrameLayout inherits ViewGroup's cached layout-mode invalidation;
        // View's protected super is empty. Internal cleanup still follows the
        // complete Decor override in View.dispatchDetachedFromWindow.
        self.group().on_detached_from_window_super();
        let window = self.window()?;
        let callback = window.callback()?;
        if let Some(callback) = callback {
            if self.feature_id < 0 { callback.on_detached_from_window()?; }
        }
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_window_fields.upgrade().ok_or_else(|| unpaired("released PhoneWindow detach fields"))?;
        if self.feature_id < 0 {
            let restore = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_menu_restore.take();
            if let Some(restore) = restore { restore.unregister()?; }
        }
        let parent = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_content_parent.clone();
        if let Some(toolbar) = super::super::material_decor_toolbar(parent)? {
            unsafe { toolbar.dismiss_popups()?; }
        }
        self.detach_primary_action_mode_popup()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_toolbar.is_some() {
            return Err(unpaired("FloatingToolbar.dismiss"));
        }
        self.remove_background_blur_drawable(read)?;
        unsafe { super::super::close_context_menu(&phone)?; }
        // Only the main Decor closes its options menu here. A panel's Decor can
        // detach while the same menu is reopening in its other presentation.
        if self.feature_id < 0 {
            let panel = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).panels.as_ref()
                .and_then(|panels| panels.first()).and_then(Clone::clone);
            if let Some(menu) = panel.and_then(|panel| panel.menu()) { menu.close(true)?; }
        }
        self.release_threaded_renderer()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_resize_callbacks_added {
            let root = self.view().get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let callback: Arc<dyn crate::native_view_root_impl::WindowCallbacks> = self.same.upgrade()
                .ok_or_else(|| unpaired("released Decor callback removal"))?;
            root.remove_window_callbacks(Some(&callback));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window_resize_callbacks_added = false;
        }
        self.pending_insets_controller.detach();
        Ok(())
    }

    unsafe fn remove_background_blur_drawable(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cross_window_blur_enabled_listener.is_some() {
            return Err(unpaired("WindowManager.removeCrossWindowBlurEnabledListener"));
        }
        self.view().observer_in_read(read)?.remove_on_pre_draw_listener(Some(&self.background_blur_on_pre_draw_listener))?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_blur.take();
        drop(retired);
        self.update_background_drawable()
    }

    unsafe fn release_threaded_renderer(&self) -> Result<(), CallbackFailure> {
        let background = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resizing_background.clone();
        if let Some(background) = background {
            let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_background_drawable_callback.clone();
            if let Some(callback) = callback {
                crate::native_graphics_drawable::borrow_instance(super::drawable_handle(&background)).set_callback(Some(callback));
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .last_background_drawable_callback.take();
                drop(retired);
            }
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).backdrop_frame_renderer.is_some() {
            return Err(unpaired("BackdropFrameRenderer.releaseRenderer"));
        }
        Ok(())
    }
}

impl crate::native_view_root_impl::WindowCallbacks for DecorView {
    unsafe fn on_content_drawn(&self, _offset_x: i32, _offset_y: i32, _width: i32, _height: i32)
        -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).backdrop_frame_renderer.is_some() {
            return Err(unpaired("BackdropFrameRenderer.onContentDrawn"));
        }
        Ok(false)
    }
    unsafe fn on_request_draw(&self, report_next_draw: bool) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).backdrop_frame_renderer.is_some() {
            return Err(unpaired("BackdropFrameRenderer.onRequestDraw"));
        } else if report_next_draw && self.view().is_attached_to_window() {
            self.view().get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .report_draw_finish();
        }
        Ok(())
    }
    unsafe fn on_post_draw(&self, canvas: &crate::native_view::RecordingCanvas) -> Result<(), CallbackFailure> {
        let draw = self.fields.lock().unwrap_or_else(|e| e.into_inner()).draw_legacy_navigation_bar_background;
        if !draw || self.fields.lock().unwrap_or_else(|e| e.into_inner()).draw_legacy_navigation_bar_background_handled {
            return Ok(());
        }
        let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).navigation_color.view.clone();
        let Some(view) = view else { return Ok(()); };
        let bounds = view.bounds();
        let paint = self.fields.lock().unwrap_or_else(|e| e.into_inner())
            .legacy_navigation_bar_background_paint.as_borrowed_native_handle();
        let paint = crate::native_graphics_paint::borrow_native(paint)?;
        canvas.draw_rect_with_native_paint(bounds[0] as f32, bounds[1] as f32, bounds[2] as f32, bounds[3] as f32, &paint)
    }
    unsafe fn on_window_drag_resize_end(&self) -> Result<(), CallbackFailure> {
        self.release_threaded_renderer()?;
        // No current Root producer enters dragging; updateColorViews and the
        // renderer invalidation must be paired when this future event arrives.
        Err(unpaired("Decor updateColorViews on drag resize end"))
    }
}
