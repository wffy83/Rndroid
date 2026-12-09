// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root.relayoutWindow and its same-object BLAST Surface producer.
//! Main-owner operations do not hold Root storage across Context/Host/View or
//! HWUI callbacks. Session writes its actual six OUT objects in place.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use std::sync::{Arc, atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}}};

pub(super) trait TransformHintChangedListener: Send + Sync {
    /// # Safety
    /// Invoke on the original Root relayout owner, retaining this callback's
    /// actual allocation/component/code through the call and failure release.
    unsafe fn on_transform_hint_changed(&self, hint: i32) -> Result<(), CallbackFailure>;
}

// Same original process-static callback and volatile sAnrReported. Native
// registration does not replay it. The future AM ANR call is explicitly unpaired.
static ANR_REPORTED: AtomicBool = AtomicBool::new(false);
static TRANSACTION_HANG_CALLBACK: once_cell::sync::Lazy<Arc<dyn crate::native_blast_buffer_queue::TransactionHangCallback>> =
    once_cell::sync::Lazy::new(|| Arc::new(TransactionHangCallback));
struct TransactionHangCallback;
impl crate::native_blast_buffer_queue::TransactionHangCallback for TransactionHangCallback {
    fn on_transaction_hang(&self, _reason: &[u16]) -> Result<(), CallbackFailure> {
        if ANR_REPORTED.load(SeqCst) { return Ok(()); }
        ANR_REPORTED.store(true, SeqCst);
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        Err(unpaired("Root TransactionHangCallback ActivityManager.appNotResponding"))
    }
}

impl ViewRootImpl {
    pub(super) fn use_blast(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.use_blast_adapter && !fields.force_disable_blast
    }

    pub(super) unsafe fn update_blast_surface_if_needed(&self) -> Result<(), CallbackFailure> {
        if !self.surface_control.is_valid() { return Ok(()); }
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone();
        if let Some(blast) = blast.filter(|blast| blast.is_same_surface_control(&self.surface_control)) {
            let size = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_size;
            blast.update(&self.surface_control, size[0], size[1],
                self.window_attributes.attributes().format.load(Relaxed));
            return Ok(());
        }
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone();
        if let Some(blast) = blast { blast.destroy()?; }
        let (tag, size) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.tag.clone(), fields.surface_size)
        };
        let blast = Arc::new(crate::native_blast_buffer_queue::BLASTBufferQueue::new_with_surface(
            &tag, &self.surface_control, size[0], size[1],
            self.window_attributes.attributes().format.load(Relaxed)));
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.replace(blast);
        drop(previous);
        // Each original field access follows the preceding native call/release.
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        blast.set_transaction_hang_callback(Some(TRANSACTION_HANG_CALLBACK.clone()));
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let surface = blast.create_surface();
        self.surface.transfer_from(surface.as_deref())
    }

    pub(super) unsafe fn relayout_window(&self, params: Option<&WindowAttributesReference>,
        view_visibility: i32, insets_pending: bool) -> Result<i32, CallbackFailure> {
        let configuration_am = self.configuration_reference()?;
        let configuration_wm = self.last_reported_merged_configuration.global_reference();
        let win_configuration = self.compat_window_configuration_reference()?;
        let (measured_width, measured_height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.measured_width, fields.measured_height)
        };
        let local_layout = crate::native_view_root_impl::local_layout()?
            && self.view_frame_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags & 1 == 0
            && self.window_attributes.attributes().window_type.load(Relaxed) != 3
            && {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.sync_seq_id <= fields.last_sync_seq_id
            }
            && configuration_am.snapshot().window.diff(&configuration_wm.snapshot().window, false) == 0;
        let relayout_async = if local_layout {
            let controller = self.insets_controller.get().expect("original InsetsController assigned");
            let state = controller.state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut cutout_safe = Rect::default();
            state.get_default_display_cutout_safe(&mut cutout_safe)?;
            let attrs = self.window_attributes.for_rotation(win_configuration.snapshot().rotation)?;
            // These original owner calculations have no APP/Host callback.
            self.window_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .compute_frames(attrs.attributes(), &state, cutout_safe,
                    win_configuration.snapshot().bounds, win_configuration.snapshot().windowing_mode,
                    measured_width, measured_height, controller.requested_visible_types(), 1.0,
                    &mut self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
            drop(state);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame_in_screen =
                self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
            let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .translator.clone();
            if let Some(translator) = translator {
                translator.translate_rect_in_app_window_to_screen(Some(&mut self.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).win_frame_in_screen));
            }
            let old_frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_layout_frame;
            let new_frame = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
            let position_changed = new_frame.top != old_frame.top || new_frame.left != old_frame.left;
            let size_changed = new_frame.width() != old_frame.width() || new_frame.height() != old_frame.height();
            !position_changed || !size_changed
        } else { false };

        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let app_scale = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).application_scale;
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        let restore = params.is_some() && translator.is_some();
        if let (Some(params), Some(translator)) = (params, translator.as_ref()) {
            params.attributes().backup();
            translator.translate_window_layout(params.attributes());
        }
        if let Some(params) = params {
            let original_type = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .original_window_type;
            if original_type != params.attributes().window_type.load(Relaxed)
                && *self.target_sdk.get().expect("original target SDK assigned") < 14 {
                let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
                let mut message: Vec<u16> = "Window type can not be changed after the window is added; ignoring change of "
                    .to_utf16_vec();
                let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
                match view {
                    Some(view) => message.extend(view.rooted()?.allocation()?.to_string_utf16()?),
                    None => message.extend("null".encode_utf16()),
                }
                native_log_println::println_buffer(3, 5, &tag, &message);
                params.attributes().window_type.store(original_type, Relaxed);
            }
        }
        let requested_width = (measured_width as f32 * app_scale + 0.5) as i32;
        let requested_height = (measured_height as f32 * app_scale + 0.5) as i32;
        let seq = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.relayout_seq = fields.relayout_seq.wrapping_add(1);
            fields.relayout_seq
        };
        let request = crate::native_window_session_client::RelayoutWindowRequest {
            window: Some(self.window.get().expect("original W assigned").client().clone()),
            attributes: params.cloned(), requested_width, requested_height, view_visibility,
            flags: i32::from(insets_pending), seq,
            last_sync_seq_id: self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_sync_seq_id,
        };
        let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let relayout_result = if relayout_async {
            session.relayout_async_status(&request)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            0
        } else {
            let result = {
                // Original mutable OUT writes, including partial reply failures.
                // Current W callbacks prepare IN reports and enqueue H; none
                // accesses these UI-owned outputs. No Root/AttachInfo guard or
                // output guard survives the ensuing Host/Insets dispatch.
                let mut frames = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut state = self.temp_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                session.relayout_status(&request, &mut crate::native_window_session_client::RelayoutWindowOutputs {
                    frames: &mut frames, merged_configuration: &self.pending_merged_configuration,
                    surface_control: &self.surface_control, insets_state: &mut state,
                    active_controls: &self.temp_controls, bundle: &self.relayout_bundle,
                }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            };
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).relayout_requested = true;
            let maybe_sync_seq = self.relayout_bundle.get_int("seqid", 0)?;
            if maybe_sync_seq > 0 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_seq_id = maybe_sync_seq;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame_in_screen =
                self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
            let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .translator.clone();
            if let Some(translator) = translator {
                {
                    let mut frames = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    translator.translate_rect_in_screen_to_app_window(Some(&mut frames.frame));
                    translator.translate_rect_in_screen_to_app_window(Some(&mut frames.display_frame));
                    translator.translate_rect_in_screen_to_app_window(frames.attached_frame.as_mut());
                }
                translator.translate_insets_state_in_screen_to_app_window(Some(&mut self.temp_insets.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)))?;
                translator.translate_source_controls_in_screen_to_app_window(self.temp_controls.get().as_deref())?;
            }
            let compat_scale = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).compat_scale;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inv_compat_scale = 1.0 / compat_scale;
            crate::native_compatibility_info_translator::apply_override_scale_to_merged_if_needed(Some(&self.pending_merged_configuration))?;
            let controller = self.insets_controller.get().expect("original InsetsController assigned");
            controller.on_state_changed_reference(Some(&self.temp_insets))?;
            controller.on_controls_changed(self.temp_controls.get().as_deref())?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_always_consume_system_bars = result & 8 != 0;
            result
        };

        // Two independent original Display getters, not a captured DisplayInfo.
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let install = crate::native_display_manager_global::display_install_orientation(&display)?;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rotation = crate::native_display_manager_global::display_rotation(&display)?;
        let transform_hint = crate::native_surface_control_client::rotation_to_buffer_transform(install.wrapping_add(rotation) % 4);
        let (frame_in_screen, drag_resizing) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.win_frame_in_screen, fields.pending_drag_resizing)
        };
        let size = crate::native_window_layout::WindowLayout::compute_surface_size(self.window_attributes.attributes(),
            win_configuration.snapshot().max_bounds, requested_width, requested_height,
            frame_in_screen, drag_resizing);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_size = size;
        let (transform_changed, size_changed) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (transform_hint != fields.last_transform_hint, fields.last_surface_size != fields.surface_size)
        };
        if self.current_renderer().is_some() && (transform_changed || size_changed || relayout_result & 2 == 2)
            && self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.pause() {
                self.dirty_entire_window();
        }
        if self.surface_control.is_valid() && !crate::native_hardware_renderer::HardwareRenderer::is_drawing_enabled() {
            let size = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_size;
            self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_window_crop(&self.surface_control, size[0], size[1])?.apply();
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_transform_hint = transform_hint;
        self.surface_control.set_transform_hint(transform_hint);
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_capture_manager.is_some() {
            return Err(unpaired("Root relayout ContentCaptureManager main session/window bounds"));
        }
        if self.surface_control.is_valid() {
            if !self.use_blast() { self.surface.copy_from_surface_control(Some(&self.surface_control))?; }
            else { self.update_blast_surface_if_needed()?; }
            if let Some(renderer) = self.current_renderer() {
                let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blast_buffer_queue.clone();
                renderer.set_surface_control(Some(self.surface_control.clone()), blast)?;
            }
            self.update_render_hdr_sdr_ratio()?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).previous_transform_hint != transform_hint {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).previous_transform_hint = transform_hint;
                self.dispatch_transform_hint_changed(transform_hint)?;
            }
        } else {
            if let Some(renderer) = self.current_renderer() {
                if renderer.pause() { self.dirty_entire_window(); }
            }
            self.destroy_surface()?;
        }
        // Original restore is normal-only; failed IPC/Insets/Surface operations
        // retain the translated LayoutParams prefix rather than rolling it back.
        if restore { params.expect("original restore flag").attributes().restore(); }
        self.set_frame(|| self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame, true)?;
        Ok(relayout_result)
    }

    fn dirty_entire_window(&self) {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *fields.dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Rect { left: 0, top: 0, right: fields.width, bottom: fields.height };
    }

    unsafe fn dispatch_transform_hint_changed(&self, hint: i32) -> Result<(), CallbackFailure> {
        let listeners = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transform_hint_listeners.clone();
        for listener in listeners { listener.on_transform_hint_changed(hint)?; }
        Ok(())
    }
}

fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
