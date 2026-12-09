// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Engine.updateSurface commit/lock/callback/finally boundaries.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::engine_object::{Engine, java_max_float};
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_surface_control_client::{SurfaceControlBuilder, SurfaceCreateError, Transaction};
use crate::native_window_session_client::{AddWindowRequest, AddWindowOutputs, RelayoutWindowRequest, RelayoutWindowOutputs};
use std::sync::{Arc, atomic::Ordering::Relaxed};

impl Engine {
    pub(crate) fn update_surface(&self, force_relayout: bool, force_report: bool, mut redraw_needed: bool)
        -> Result<(), CallbackFailure> {
        if self.destroyed() { warning("Ignoring updateSurface due to destroyed")?; return Ok(()); }
        let mut fixed_size = false;
        let mut width = self.holder.requested_width();
        if width <= 0 { width = -1; } else { fixed_size = true; }
        let mut height = self.holder.requested_height();
        if height <= 0 { height = -1; } else { fixed_size = true; }
        let creating = !self.fields.lock().unwrap().created;
        let surface_creating = !self.fields.lock().unwrap().surface_created;
        let format_changed = self.fields.lock().unwrap().format != self.holder.requested_format();
        let mut size_changed = { let f = self.fields.lock().unwrap(); f.width != width || f.height != height };
        let mut insets_changed = !self.fields.lock().unwrap().created;
        let type_changed = self.fields.lock().unwrap().kind != self.holder.requested_type();
        let flags_changed = { let f = self.fields.lock().unwrap();
            f.current_window_flags != f.window_flags || f.current_window_private_flags != f.window_private_flags };
        // Preserve OR evaluation: wrapper is read only if every preceding term is false.
        if !(force_relayout || creating || surface_creating || format_changed || size_changed || type_changed
            || flags_changed || redraw_needed || !self.original_wrapper()?.shown_reported()) { return Ok(()); }
        let result = (|| {
            self.fields.lock().unwrap().width = width;
            self.fields.lock().unwrap().height = height;
            self.fields.lock().unwrap().format = self.holder.requested_format();
            self.fields.lock().unwrap().kind = self.holder.requested_type();
            self.layout.x.store(0, Relaxed); self.layout.y.store(0, Relaxed);
            self.layout.format.store(self.fields.lock().unwrap().format, Relaxed);
            let flags = self.fields.lock().unwrap().window_flags;
            self.fields.lock().unwrap().current_window_flags = flags;
            self.layout.flags.store(flags | 0x200 | 0x10000 | 0x100 | 8, Relaxed);
            // The retained config, not a pre-relayout snapshot: the following
            // round/mode reads must see mutations of this same final object.
            let config = self.merged_configuration.merged_reference();
            let max_bounds = config.with_fields_mut(|c| c.window.max_bounds);
            if width == -1 && height == -1 {
                self.layout.width.store(width, Relaxed); self.layout.height.store(height, Relaxed);
                self.layout.flags.fetch_and(!0x4000, Relaxed);
            } else {
                let scale = java_max_float(max_bounds.width() as f32 / width as f32, max_bounds.height() as f32 / height as f32);
                self.layout.width.store((width as f32 * scale + 0.5) as i32, Relaxed);
                self.layout.height.store((height as f32 * scale + 0.5) as i32, Relaxed);
                self.layout.flags.fetch_or(0x4000, Relaxed);
            }
            let private = self.fields.lock().unwrap().window_private_flags;
            self.fields.lock().unwrap().current_window_private_flags = private;
            self.layout.private_flags.store(private, Relaxed);
            self.layout.memory_type.store(self.fields.lock().unwrap().kind, Relaxed);
            let token = self.fields.lock().unwrap().window_token.clone();
            let retired = std::mem::replace(&mut *self.layout.token.lock().unwrap(), token); drop(retired);
            if !self.fields.lock().unwrap().created {
                self.layout.window_type.store(self.original_wrapper()?.window_type, Relaxed);
                self.layout.gravity.store(0x800033, Relaxed); self.layout.fit_insets_types.store(0, Relaxed);
                let name = self.enclosing_service()?.class_name()?;
                let retired = self.layout.title.lock().unwrap().replace(Arc::from(name)); drop(retired);
                self.layout.window_animations.store(super::engine_object::r::ANIMATION_WALLPAPER as i32, Relaxed);
                let channel = Arc::new(crate::native_framework_input_channel::InputChannel::new_uninitialized());
                let window = self.window.binder()?;
                let display = self.fields.lock().unwrap().display.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut attached = Rect::default(); let mut scale = [0.0];
                let code = self.session()?.add_to_display_status(&AddWindowRequest {
                    window: Some(window.as_binder()), attributes: Some(self.layout_reference()), view_visibility: 0,
                    display_id: display.id(), requested_visible_types: !8,
                }, &mut AddWindowOutputs { input_channel: Some(channel.as_ref()), insets_state: &mut self.insets_state.lock().unwrap(),
                    active_controls: &self.temp_controls, attached_frame: &mut attached, size_compat_scale: Some(&mut scale) })
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if code < 0 { warning("Failed to add window while updating wallpaper surface.")?; return Ok(()); }
                self.session()?.set_should_zoom_out_wallpaper_status(Some(&window.as_binder()), self.subclass()?.should_zoom_out_wallpaper())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                self.fields.lock().unwrap().created = true;
                self.install_input_receiver(channel)?;
            }
            let surface_lock = self.holder.surface_lock.lock();
            self.fields.lock().unwrap().drawing_allowed = true;
            let locked = (|| {
                *self.layout.surface_insets.lock().unwrap() = if !fixed_size {
                    *self.original_wrapper()?.display_padding.lock().unwrap()
                } else { Rect::default() };
                let surface = self.fields.lock().unwrap().surface_control.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // These mutable OUTs are the original field instances, with
                // their prefix mutations retained on local and remote errors.
                let requested_width = self.fields.lock().unwrap().width;
                let requested_height = self.fields.lock().unwrap().height;
                let relayout = self.session()?.relayout_status(&RelayoutWindowRequest {
                    window: Some(self.window.binder()?), attributes: Some(self.layout_reference()),
                    requested_width, requested_height, view_visibility: 0, flags: 0, seq: 0, last_sync_seq_id: 0,
                }, &mut RelayoutWindowOutputs { frames: &mut self.win_frames.lock().unwrap(), merged_configuration: &self.merged_configuration,
                    surface_control: &surface, insets_state: &mut self.insets_state.lock().unwrap(), active_controls: &self.temp_controls,
                    bundle: &self.sync_seq_id_bundle }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                let out_bounds = self.merged_configuration.merged_reference().with_fields_mut(|c| c.window.max_bounds);
                if out_bounds != max_bounds {
                    info(&format!("Retry updateSurface because bounds changed from relayout: {} -> {}", rect_text(max_bounds), rect_text(out_bounds)))?;
                    return Ok(None);
                }
                let display = self.fields.lock().unwrap().display.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let rotation = crate::native_display_manager_global::display_install_orientation(&display)?
                    .wrapping_add(crate::native_display_manager_global::display_rotation(&display)?) % 4;
                let hint = crate::native_surface_control_client::rotation_to_buffer_transform(rotation);
                surface.set_transform_hint(hint);
                let frame = self.win_frames.lock().unwrap().frame;
                let dimensions = crate::native_window_layout::WindowLayout::compute_surface_size(&self.layout, max_bounds, requested_width, requested_height, frame, false);
                *self.surface_size.lock().unwrap() = (dimensions[0], dimensions[1]);
                if surface.is_valid() {
                    if self.fields.lock().unwrap().bbq_surface_control.is_none() {
                        let mut builder = SurfaceControlBuilder::new_without_session();
                        let bbq = builder.set_name("Wallpaper BBQ wrapper").set_hidden(false).set_blast_layer()
                            .set_parent(surface).set_callsite("Wallpaper#relayout").build().map_err(SurfaceCreateError::into_callback_failure)?;
                        let retired = self.fields.lock().unwrap().bbq_surface_control.replace(bbq.clone()); drop(retired);
                        Transaction::new().set_default_frame_rate_compatibility(&bbq, 102)?.apply();
                    }
                    let bbq = self.fields.lock().unwrap().bbq_surface_control.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    bbq.set_transform_hint(hint);
                    let format = self.fields.lock().unwrap().format;
                    if let Some(blast) = self.get_or_create_blast_surface(dimensions[0], dimensions[1], format)? {
                        self.holder.surface().transfer_from(Some(&blast))?;
                    }
                }
                if *self.last_surface_size.lock().unwrap() != (dimensions[0], dimensions[1]) { *self.last_surface_size.lock().unwrap() = (dimensions[0], dimensions[1]); }
                let frame = self.win_frames.lock().unwrap().frame;
                let mut current_width = frame.width(); let mut current_height = frame.height();
                let raw_cutout = self.insets_state.lock().unwrap().display_cutout().cloned();
                let mut visible = frame; visible.intersect(self.insets_state.lock().unwrap().display_frame());
                let (round, mode) = config.with_fields_mut(|c| (c.screen_layout & 0x300 == 0x200, c.window.windowing_mode));
                let mut insets = self.insets_state.lock().unwrap().calculate_window_insets(visible, None,
                    crate::native_insets_state::WindowInsetsCalculation { is_screen_round: round, always_consume_system_bars: false,
                        legacy_soft_input_mode: self.layout.soft_input_mode.load(Relaxed), legacy_window_flags: self.layout.flags.load(Relaxed),
                        legacy_system_ui_flags: 0, window_type: self.layout.window_type.load(Relaxed), windowing_mode: mode }, None)?;
                if !fixed_size {
                    let padding = *self.original_wrapper()?.display_padding.lock().unwrap();
                    current_width = current_width.wrapping_add(padding.left.wrapping_add(padding.right));
                    current_height = current_height.wrapping_add(padding.top.wrapping_add(padding.bottom));
                    insets = insets.inset_unchecked([padding.left.wrapping_neg(), padding.top.wrapping_neg(), padding.right.wrapping_neg(), padding.bottom.wrapping_neg()])?;
                } else { current_width = width; current_height = height; }
                if self.fields.lock().unwrap().current_width != current_width { size_changed = true; self.fields.lock().unwrap().current_width = current_width; }
                if self.fields.lock().unwrap().current_height != current_height { size_changed = true; self.fields.lock().unwrap().current_height = current_height; }
                let content = insets.system_window_insets().to_rect(); let stable = insets.stable_insets().to_rect();
                let cutout = insets.display_cutout().cloned().or(raw_cutout);
                insets_changed |= *self.dispatched_content_insets.lock().unwrap() != content;
                insets_changed |= *self.dispatched_stable_insets.lock().unwrap() != stable;
                insets_changed |= { let old = self.dispatched_display_cutout.lock().unwrap();
                    let old = old.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    cutout.as_ref().map_or(true, |cutout| old != cutout) };
                self.holder.set_surface_frame_size(current_width, current_height);
                Ok(Some((relayout, content, stable, cutout)))
            })();
            let locked = match locked {
                // The explicit Java lock has NO finally around relayout.
                Err(error) => { std::mem::forget(surface_lock); return Err(error); }
                Ok(result) => { drop(surface_lock); result }
            };
            let Some((relayout, content, stable, cutout)) = locked else {
                self.fields.lock().unwrap().drawing_allowed = false;
                self.original_wrapper()?.retry_surface_after_bounds_change(redraw_needed)?; return Ok(());
            };
            if !self.holder.surface().is_valid() { self.report_surface_destroyed()?; return Ok(()); }
            let callbacks = (|| {
                let mut did_surface = false; self.holder.unget_callbacks();
                if surface_creating {
                    self.fields.lock().unwrap().is_creating = true; did_surface = true;
                    begin("WPMS.Engine.onSurfaceCreated"); self.subclass()?.on_surface_created()?; end();
                    if let Some(callbacks) = self.holder.get_callbacks() { for callback in callbacks { callback.surface_created(&self.holder)?; } }
                }
                redraw_needed |= creating || relayout & 1 != 0;
                if force_report || creating || surface_creating || format_changed || size_changed {
                    did_surface = true;
                    let (format, width, height) = { let f = self.fields.lock().unwrap(); (f.format, f.current_width, f.current_height) };
                    begin("WPMS.Engine.onSurfaceChanged"); self.subclass()?.on_surface_changed(format, width, height)?; end();
                    if let Some(callbacks) = self.holder.get_callbacks() { for callback in callbacks { callback.surface_changed(&self.holder, format, width, height)?; } }
                }
                if insets_changed {
                    *self.dispatched_content_insets.lock().unwrap() = content; *self.dispatched_stable_insets.lock().unwrap() = stable;
                    let retired = std::mem::replace(&mut *self.dispatched_display_cutout.lock().unwrap(), cutout); drop(retired);
                    begin("WPMS.Engine.onApplyWindowInsets"); // Image inherits the empty original method.
                    end();
                }
                if redraw_needed || size_changed {
                    begin("WPMS.Engine.onSurfaceRedrawNeeded"); self.subclass()?.on_surface_redraw_needed()?; end();
                    if let Some(callbacks) = self.holder.get_callbacks() { for callback in callbacks {
                        if let Some(redraw) = callback.redraw_callback() { redraw.surface_redraw_needed(&self.holder)?; }
                    } }
                }
                if did_surface && !self.fields.lock().unwrap().reported_visible {
                    if self.fields.lock().unwrap().is_creating { begin("WPMS.Engine.onVisibilityChanged-true"); end(); }
                    begin("WPMS.Engine.onVisibilityChanged-false"); end(); // Original empty Image inherited body.
                }
                Ok(())
            })();
            // Original finally, including Error/unknown failures. Each tail
            // failure replaces the callback failure without synthesizing cause.
            self.fields.lock().unwrap().is_creating = false; self.fields.lock().unwrap().surface_created = true;
            if redraw_needed {
                self.session()?.finish_drawing_status(Some(&self.window.binder()?.as_binder()), None, i32::MAX)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                self.process_local_colors()?;
            }
            // Selected non-preview Engine has mPreviewSurfacePosition == null.
            self.report_engine_shown(self.subclass()?.should_wait_for_engine_shown())?;
            callbacks
        })();
        if let Err(original) = result { if !native_binder_death::is_remote_callback_failure(&original) { return Err(original); } }
        Ok(())
    }
    fn layout_reference(&self) -> crate::native_window_manager_layout_params::WindowAttributesReference {
        crate::native_window_manager_layout_params::WindowAttributesReference::from_attributes(self.layout.clone())
    }
    fn get_or_create_blast_surface(&self, width: i32, height: i32, format: i32)
        -> Result<Option<Arc<crate::native_surface::Surface>>, CallbackFailure> {
        let queue = self.fields.lock().unwrap().blast_buffer_queue.clone();
        let bbq = self.fields.lock().unwrap().bbq_surface_control.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(queue) = queue { queue.update(&bbq, width, height, format); Ok(None) }
        else {
            let queue = Arc::new(crate::native_blast_buffer_queue::BLASTBufferQueue::new_with_surface(&"Wallpaper".to_utf16_vec(), &bbq, width, height, format));
            let retired = self.fields.lock().unwrap().blast_buffer_queue.replace(queue.clone()); drop(retired);
            Ok(queue.create_surface())
        }
    }
}
fn begin(name: &str) { native_trace_client::trace_begin(1 << 12, Some(name)); }
fn end() { native_trace_client::trace_end(1 << 12); }
fn warning(message: &str) -> Result<(), CallbackFailure> { crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
    Some(&"WallpaperService".to_utf16_vec()), Some(&message.to_utf16_vec())).map(|_| ()) }
fn info(message: &str) -> Result<(), CallbackFailure> { crate::native_log_output::info_nullable(crate::native_log_output::MAIN,
    Some(&"WallpaperService".to_utf16_vec()), Some(&message.to_utf16_vec())).map(|_| ()) }
fn rect_text(rect: Rect) -> String { rect.to_string_native() }
