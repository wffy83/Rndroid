// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Root -> same AttachInfo renderer field, not another renderer cache.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use super::ViewRootImpl;
use native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, Looper,
    MessageOptions, TypedEventDispatcher};
use crate::native_threaded_renderer::ThreadedRenderer;
use std::sync::{Arc, Weak};

struct HdrRatioChanged { root: Weak<ViewRootImpl> }
impl native_display_client::HdrSdrRatioListener for HdrRatioChanged {
    unsafe fn on_hdr_sdr_ratio_changed(&self, _: &native_display_client::Display)
        -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("registered/queued executor retains same complete Root");
        root.update_render_hdr_sdr_ratio()?;
        root.invalidate_root()
    }
}

impl ViewRootImpl {
    /// Original enableHardwareAcceleration, including the compatibility early
    /// return and field commits after color/force-dark calls. It issues no draw.
    pub(super) unsafe fn enable_hardware_acceleration(&self,
        attributes: &crate::native_window_manager_layout_params::WindowAttributes)
        -> Result<(), CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_accelerated = false;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_acceleration_requested = false;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.is_some() { return Ok(()); }
        if attributes.flags.load(std::sync::atomic::Ordering::Relaxed) & 0x0100_0000 == 0 {
            return Ok(());
        }
        let force = attributes.private_flags.load(std::sync::atomic::Ordering::Relaxed) & 2 != 0;
        if !ThreadedRenderer::class_renderer_enabled() && !force { return Ok(()); }
        if let Some(previous) = self.current_renderer() { previous.destroy()?; }
        let insets = *attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let has_insets = insets.left != 0 || insets.right != 0 || insets.top != 0 || insets.bottom != 0;
        let translucent = attributes.format.load(std::sync::atomic::Ordering::Relaxed) != -1 || has_insets;
        let title = attributes.get_title();
        let renderer = ThreadedRenderer::create(Some(self.context.as_ref()), translucent, Some(&title))?;
        let previous = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .threaded_renderer.replace(renderer.reference());
        drop(previous);
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone();
        renderer.set_surface_control(Some(self.surface_control.clone()), blast)?;
        self.update_color_mode_if_needed(attributes.color_mode.load(std::sync::atomic::Ordering::Relaxed))?;
        self.update_render_hdr_sdr_ratio()?;
        self.update_force_dark_mode()?;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_accelerated = true;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_acceleration_requested = true;
        let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_renderer_observer.clone();
        if let Some(observer) = observer { renderer.add_observer(&observer); }
        Ok(())
    }

    pub(super) unsafe fn update_render_hdr_sdr_ratio(&self) -> Result<(), CallbackFailure> {
        let desired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .desired_hdr_sdr_ratio;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ratio = crate::native_display_manager_global::display_hdr_sdr_ratio(&display)?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.render_hdr_sdr_ratio = if desired.is_nan() { desired }
            else if ratio.is_nan() { ratio }
            else if desired == 0.0 && ratio == 0.0 {
                f32::from_bits(desired.to_bits() | ratio.to_bits())
            } else if desired <= ratio { desired } else { ratio };
        fields.update_hdr_sdr_ratio_info = true;
        Ok(())
    }

    pub(super) unsafe fn update_color_mode_if_needed(&self, mut mode: i32)
        -> Result<(), CallbackFailure> {
        if self.current_renderer().is_none() { return Ok(()); }
        if mode == 2 || mode == 3 {
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !crate::native_display_manager_global::display_is_hdr_sdr_ratio_available(&display)? { mode = 1; }
        }
        if mode != 4 {
            let resources = self.context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = crate::native_system_resources::reference_configuration_object(
                resources.borrowed_handle()).map_err(super::resource_failure)?;
            if !configuration.snapshot().is_screen_wide_color_gamut() { mode = 0; }
        }
        // Resources/display callbacks may replace the AttachInfo field. Java
        // reads mThreadedRenderer again at the actual invocation, not at its guard.
        let renderer = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ratio = renderer.set_color_mode(mode);
        if ratio != self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).desired_hdr_sdr_ratio {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).desired_hdr_sdr_ratio = ratio;
            self.update_render_hdr_sdr_ratio()?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).desired_hdr_sdr_ratio < 1.01 {
                // Unlike updateInternalDisplay, this original branch always
                // calls unregister, even when the consumer field is null.
                let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .hdr_sdr_ratio_listener.clone();
                crate::native_display_manager_global::display_unregister_hdr_sdr_ratio_listener(&display, listener.as_ref())?;
                let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .hdr_sdr_ratio_listener.take();
                drop(previous);
            } else {
                let listener: Arc<dyn native_display_client::HdrSdrRatioListener> = Arc::new(
                    HdrRatioChanged { root: self.same.clone() });
                let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .hdr_sdr_ratio_listener.replace(listener);
                drop(previous);
                self.register_current_hdr_sdr_ratio_listener()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn unregister_current_hdr_sdr_ratio_listener(&self) -> Result<(), CallbackFailure> {
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hdr_sdr_ratio_listener.clone();
        if let Some(listener) = listener {
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(display) = display {
                crate::native_display_manager_global::display_unregister_hdr_sdr_ratio_listener(&display, Some(&listener))?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn register_current_hdr_sdr_ratio_listener(&self) -> Result<(), CallbackFailure> {
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hdr_sdr_ratio_listener.clone();
        if let Some(listener) = listener {
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(display) = display {
                let executor = crate::native_display_manager_client::DisplayListenerExecutor::ViewRootPost(self.outward_handler()?);
                crate::native_display_manager_global::display_register_hdr_sdr_ratio_listener(&display, &executor, Some(listener))?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn update_force_dark_mode(&self) -> Result<(), CallbackFailure> {
        if self.current_renderer().is_none() { return Ok(()); }
        let resources = self.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::reference_configuration_object(
            resources.borrowed_handle()).map_err(super::resource_failure)?;
        let mut use_auto_dark = configuration.snapshot().ui_mode & 0x30 == 0x20;
        if use_auto_dark {
            let default = native_system_properties::get_boolean("debug.hwui.force_dark", false)
                .map_err(CallbackFailure::new)?;
            let theme = self.context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            use native_system_resources_client::styleables as r;
            let mut array = theme.obtain_styled_attributes_null_classified(&r::THEME, 0, 0)?;
            use_auto_dark = array.get_boolean_classified(r::THEME_ISLIGHTTHEME, true)?
                && array.get_boolean_classified(r::THEME_FORCEDARKALLOWED, default)?;
            array.recycle_classified()?;
        }
        let renderer = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if renderer.set_force_dark(use_auto_dark) {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            invalidate_world(&view.rooted()?.allocation()?)?;
        }
        Ok(())
    }

    pub(super) fn current_renderer(&self) -> Option<Arc<ThreadedRenderer>> {
        let renderer = self.attach_info.get().expect("original AttachInfo assigned")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .threaded_renderer.clone();
        renderer.as_ref().map(ThreadedRenderer::from_reference)
    }
    pub(super) unsafe fn notify_renderer_frame_pending(&self) -> Result<(), CallbackFailure> {
        if let Some(renderer) = self.current_renderer() { renderer.notify_frame_pending(); }
        Ok(())
    }
    pub(super) unsafe fn notify_renderer_callback_pending(&self) -> Result<(), CallbackFailure> {
        if let Some(renderer) = self.current_renderer() { renderer.notify_callback_pending(); }
        Ok(())
    }
    pub(super) unsafe fn load_renderer_system_properties(&self) -> Result<bool, CallbackFailure> {
        Ok(self.current_renderer().map_or(false, |renderer| renderer.load_system_properties()))
    }
    /// Original AnyThread Root.destroyHardwareResources. This is an actual
    /// Looper identity branch, not a blanket new UI-queue rule. A front-posted
    /// fresh Runnable retains the full same Root, including its APP image.
    pub(super) unsafe fn destroy_root_hardware_resources(&self) -> Result<(), CallbackFailure> {
        if let Some(renderer) = self.current_renderer() {
            let handler = &self.attach_info.get().expect("original AttachInfo assigned").handler;
            let on_looper = Looper::current_queue().as_ref()
                .map_or(false, |current| current.is_same_queue(&handler.queue()));
            if !on_looper {
                struct DestroyResources;
                impl TypedEventDispatcher<Arc<ViewRootImpl>> for DestroyResources {
                    fn dispatch(&self, root: Arc<ViewRootImpl>) {
                        self.try_dispatch(root).expect("direct original destruction Runnable");
                    }
                    fn try_dispatch(&self, root: Arc<ViewRootImpl>) -> Result<(), CallbackFailure> {
                        unsafe { root.destroy_root_hardware_resources() }
                    }
                }
                return match self.outward_handler()?.typed(Arc::new(DestroyResources))
                    .send_at_front(self.rooted(), MessageOptions {
                        callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                    Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                    Err(error) => Err(CallbackFailure::new(error)),
                };
            }
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().map(|view| view.rooted()).transpose()?;
            renderer.destroy_hardware_resources(view.as_ref())?;
            renderer.destroy()?;
        }
        Ok(())
    }

    /// Original destroyHardwareRenderer: HDR unregistration is first, then
    /// observer removal, hierarchy resource destruction, explicit renderer
    /// destruction and finally the original AttachInfo field commits.
    pub(super) unsafe fn destroy_hardware_renderer(&self) -> Result<(), CallbackFailure> {
        let renderer = self.current_renderer();
        self.unregister_current_hdr_sdr_ratio_listener()?;
        if let Some(renderer) = renderer {
            let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .hardware_renderer_observer.clone();
            if let Some(observer) = observer { renderer.remove_observer(&observer); }
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone();
            if let Some(view) = view { renderer.destroy_hardware_resources(Some(&view.rooted()?))?; }
            renderer.destroy()?;
            renderer.set_requested(false);
            let attach = self.attach_info.get().expect("original AttachInfo assigned");
            let previous = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .threaded_renderer.take();
            drop(previous);
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .hardware_accelerated = false;
        }
        Ok(())
    }
}

unsafe fn invalidate_world(view: &Arc<dyn crate::native_view::ViewObject>) -> Result<(), CallbackFailure> {
    view.invalidate()?;
    if let Some(group) = view.inherited_group() {
        let mut index = 0;
        while index < group.child_count() {
            group.with_child_at(index, |child|
                invalidate_world(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?))?;
            index += 1;
        }
    }
    Ok(())
}
