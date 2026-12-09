// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same H4/H5 resize arguments and Root field commits. The original IN frame
//! objects survive all configuration/View reentry; no Root field mutex spans it.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_view_root_impl::WindowResizeReport;

impl ViewRootImpl {
    pub(super) unsafe fn window_resized(&self, report: WindowResizeReport)
        -> Result<(), CallbackFailure> {
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added {
            return Ok(());
        }
        crate::native_compatibility_info_translator::apply_override_scale_to_merged_if_needed(
            report.merged.as_deref())?;
        let frames = report.frames.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        // The final frame/displayFrame members remain this same IN allocation.
        // The nullable attached member is read once at the original local assignment.
        let mut attached = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attached_frame;
        if let Some(translator) = translator {
            let mut value = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            translator.translate_rect_in_screen_to_app_window(Some(&mut value.frame));
            translator.translate_rect_in_screen_to_app_window(Some(&mut value.display_frame));
            translator.translate_rect_in_screen_to_app_window(attached.as_mut());
            if let Some(attached) = attached { value.attached_frame = Some(attached); }
        }
        let compat_scale = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compat_scale;
        let frame_changed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .win_frame != frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
        let config_changed = !self.last_reported_merged_configuration.equals(report.merged.as_deref());
        let attached_changed = crate::native_view_root_impl::local_layout()?
            && self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .attached_frame != attached;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let display_changed = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .id() != report.display_id;
        let compat_scale_changed = self.tmp_frames.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).compat_scale != compat_scale;
        if !report.report_draw && !frame_changed && !config_changed && !attached_changed
            && !display_changed && !report.force_layout && !compat_scale_changed {
            return Ok(());
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_drag_resizing = report.drag_resizing;
        self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compat_scale = compat_scale;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inv_compat_scale = 1.0 / compat_scale;
        if config_changed {
            self.perform_configuration_change(report.merged.as_deref(), false,
                if display_changed { report.display_id } else { -1 })?;
        } else if display_changed {
            self.move_to_display(report.display_id, Some(&self.last_configuration_from_resources))?;
        }
        self.set_frame(|| frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame,
            false)?;
        let display_frame = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_frame;
        self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_frame = display_frame;
        if let Some(attached) = attached {
            let mut output = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(output) = output.attached_frame.as_mut() { *output = attached; }
        }
        let resize_callbacks = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.drag_resizing && fields.use_mt_renderer
        };
        if resize_callbacks {
            self.dispatch_window_size_is_changing(|| frames.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).frame)?;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.force_next_window_relayout |= report.force_layout;
            fields.pending_always_consume_system_bars = report.always_consume_system_bars;
            fields.sync_seq_id = report.sync_seq_id.max(fields.sync_seq_id);
        }
        if report.report_draw { self.report_next_draw("resized"); }
        if frame_changed || config_changed {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
            if let Some(view) = view { force_layout(&view.rooted()?.allocation()?)?; }
        }
        self.request_layout()
    }

    pub(super) fn report_next_draw(&self, reason: &str) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.report_next_draw = true;
        fields.last_report_next_draw_reason = Some(reason.to_utf16_vec());
    }
}

unsafe fn force_layout(view: &std::sync::Arc<dyn crate::native_view::ViewObject>)
    -> Result<(), CallbackFailure> {
    view.force_layout();
    if let Some(group) = view.inherited_group() {
        let count = group.child_count();
        for index in 0..count {
            group.with_child_at(index, |child|
                force_layout(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?))?;
        }
    }
    Ok(())
}
