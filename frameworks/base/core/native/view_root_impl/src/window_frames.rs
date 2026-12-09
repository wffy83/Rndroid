// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root frame mutations. A frame argument is borrowed from its same
//! original object at each use, including after virtual Resources/Host reentry.
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;

/// The actual WindowConfiguration argument identity. The scaled branch uses
/// Root's original reusable mTempWinConfig, not a per-invocation replacement.
pub(super) enum CompatWindowConfiguration {
    Resources(crate::native_configuration::ConfigurationReference),
    Temporary(std::sync::Arc<std::sync::Mutex<crate::native_window_configuration::WindowConfiguration>>),
}
impl CompatWindowConfiguration {
    pub(super) fn snapshot(&self) -> crate::native_window_configuration::WindowConfiguration {
        match self {
            Self::Resources(configuration) => configuration.snapshot().window,
            Self::Temporary(configuration) => configuration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
        }
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn configuration_reference(&self)
        -> Result<crate::native_configuration::ConfigurationReference, CallbackFailure> {
        let resources = self.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_system_resources::reference_configuration_object(resources.borrowed_handle())
            .map_err(super::resource_failure)
    }

    pub(super) unsafe fn compat_window_configuration_reference(&self)
        -> Result<CompatWindowConfiguration, CallbackFailure> {
        let configuration = self.configuration_reference()?;
        let inverse = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inv_compat_scale;
        if inverse == 1.0 { return Ok(CompatWindowConfiguration::Resources(configuration)); }
        *self.temp_window_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            configuration.snapshot().window;
        // The original field is read again for scale, after setTo.
        let inverse = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inv_compat_scale;
        self.temp_window_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .scale(inverse);
        Ok(CompatWindowConfiguration::Temporary(self.temp_window_configuration.clone()))
    }

    pub(super) unsafe fn compat_window_configuration(&self)
        -> Result<crate::native_window_configuration::WindowConfiguration, CallbackFailure> {
        Ok(self.compat_window_configuration_reference()?.snapshot())
    }

    /// get_frame is a short pure borrow of the same Rect argument. In particular
    /// mTmpFrames.frame and mWinFrame may be changed by the intervening Android
    /// callbacks. It must not return a pre-callback captured value.
    pub(super) unsafe fn set_frame(&self, get_frame: impl Fn() -> Rect, within_relayout: bool)
        -> Result<(), CallbackFailure> {
        self.set_frame_with(&get_frame, within_relayout)
    }
    #[inline(never)]
    unsafe fn set_frame_with(&self, get_frame: &dyn Fn() -> Rect, within_relayout: bool)
        -> Result<(), CallbackFailure> {
        let frame = get_frame();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame = frame;
        if within_relayout {
            let frame = get_frame();
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_layout_frame = frame;
        }
        let configuration = self.compat_window_configuration()?;
        let pending_drag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_drag_resizing;
        let backdrop = if pending_drag && !configuration.use_window_frame_for_backdrop() {
            configuration.max_bounds
        } else { get_frame() };
        // Rect.offsetTo(0, 0) retains wrapping width/height, not clipped sizes.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_backdrop_frame = Rect { left: 0, top: 0,
                right: backdrop.right.wrapping_sub(backdrop.left),
                bottom: backdrop.bottom.wrapping_sub(backdrop.top) };
        let override_frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .override_insets_frame.clone();
        let controller = self.insets_controller.get().expect("original InsetsController assigned");
        match override_frame {
            Some(frame) => controller.on_frame_changed(|| *frame.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)),
            None => controller.on_frame_changed(get_frame),
        }
    }

    pub(super) unsafe fn maybe_handle_window_move(&self, get_frame: impl Fn() -> Rect)
        -> Result<(), CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let frame = get_frame();
        let moved = {
            let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let moved = fields.window_left != frame.left || fields.window_top != frame.top;
            if moved { fields.window_left = frame.left; fields.window_top = frame.top; }
            moved
        };
        let update_light = moved || attach.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).needs_update_light_center;
        if update_light {
            let renderer = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .threaded_renderer.clone();
            if let Some(renderer) = renderer {
                crate::native_threaded_renderer::ThreadedRenderer::from_reference(&renderer)
                    .set_light_center(attach)?;
            }
            // Normal-only assignment: a failing real metrics/HWUI call does not
            // clear the original outstanding light-center update.
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .needs_update_light_center = false;
        }
        Ok(())
    }

    pub(super) unsafe fn window_moved(&self, left: i32, top: i32)
        -> Result<(), CallbackFailure> {
        let (width, height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.added { return Ok(()); }
            (fields.win_frame.width(), fields.win_frame.height())
        };
        {
            let mut frames = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            frames.frame.left = left;
            frames.frame.right = left.wrapping_add(width);
            frames.frame.top = top;
            frames.frame.bottom = top.wrapping_add(height);
        }
        self.set_frame(|| self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .frame, false)?;
        self.maybe_handle_window_move(|| self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).win_frame)
    }
}
