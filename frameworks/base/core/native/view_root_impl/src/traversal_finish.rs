// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original performTraversals relayout/layout/draw suffix on the same Root.
//! RemoteException catch and normal-only field commits follow their original
//! scopes. Unreached positive consumers are not treated as successful no-ops.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_view::MeasureSpec;
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
impl ViewRootImpl {
    // Carry the original traversal locals, including the generation captured
    // before any system-bar callback. Do not regroup/re-read them for lint.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn finish_traversal(&self, owned: &RootOwned, host: &ViewReference, visibility: i32,
        visibility_changed: bool, should_resize: bool, computes_internal: bool,
        attributes_changed: bool, params: Option<&WindowAttributesReference>,
        layout_requested: &mut bool, generation: i32) -> Result<(), CallbackFailure> {
        let lp = self.window_attributes.attributes();
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let mut cancel_draw = false;
        let mut cancel_reason: Option<&str> = None;
        let mut sync_request = false;
        let mut relayout_result = 0;
        let mut updated_configuration = false;
        let mut surface_size_changed = false;
        let mut surface_created = false;
        let mut surface_destroyed = false;
        let mut surface_replaced = false;
        let mut insets_pending = false;
        let relayout = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.first || should_resize || visibility_changed || params.is_some() || fields.force_next_window_relayout
        };
        if relayout {
            if native_trace_client::is_tag_enabled(1 << 3) {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                native_trace_client::trace_begin(1 << 3, Some(&format!(
                    "relayoutWindow#first={}/resize={}/vis={}/params={}/force={}", fields.first,
                    should_resize, visibility_changed, params.is_some(), fields.force_next_window_relayout)));
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_next_window_relayout = false;
            insets_pending = computes_internal;
            if self.has_taken_surface_holder() {
                return Err(unpaired("Root relayout taken SurfaceHolder surface-lock/drawing-allowed"));
            }
            let mut hw_initialized = false;
            let mut dispatch_insets = false;
            let had_surface = self.surface.is_valid();
            // Original try/catch RemoteException/finally trace. Earlier Holder
            // lock and the subsequent frame/setup operations are outside it.
            let result = (|| {
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first || visibility_changed {
                    self.view_frame_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags |= 1;
                }
                relayout_result = self.relayout_window(params, visibility, computes_internal)?;
                cancel_draw = relayout_result & 16 == 16;
                cancel_reason = Some("relayout");
                let drag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_drag_resizing;
                let new_sync = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.sync_seq_id > fields.last_sync_seq_id
                };
                if new_sync {
                    let seq = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_seq_id;
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_sync_seq_id = seq;
                    self.report_next_draw("relayout");
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_buffer = true;
                    sync_request = true;
                    if !cancel_draw { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drew_once_for_sync = false; }
                }
                let control_changed = relayout_result & 2 == 2;
                if self.surface_control.is_valid() {
                    self.update_surface_opacity(lp, drag, control_changed)?;
                    if control_changed && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_decoration_cached {
                        return Err(unpaired("Root previously enabled display-decoration update"));
                    }
                    if control_changed && lp.window_type.load(Ordering::Relaxed) == 2000 {
                        const FRAME_RATE_COMPATIBILITY_NO_VOTE: i32 = 102;
                        self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .set_default_frame_rate_compatibility(&self.surface_control,
                                FRAME_RATE_COMPATIBILITY_NO_VOTE)?.apply();
                    }
                }
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).relayout_requested
                    && !self.pending_merged_configuration.equals(Some(&self.last_reported_merged_configuration)) {
                    let merged = crate::native_configuration::MergedConfiguration::copy_of(&self.pending_merged_configuration,
                        crate::native_activity_thread_package_manager::is_system())?;
                    let force = !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first;
                    self.perform_configuration_change(Some(&merged), force, -1)?;
                    updated_configuration = true;
                }
                let update_surface = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let needed = fields.update_surface_needed; fields.update_surface_needed = false; needed
                };
                surface_size_changed = false;
                {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if fields.last_surface_size != fields.surface_size {
                        surface_size_changed = true; fields.last_surface_size = fields.surface_size;
                    }
                }
                let always_changed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_always_consume_system_bars
                    != attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).always_consume_system_bars;
                self.update_color_mode_if_needed(lp.color_mode.load(Ordering::Relaxed))?;
                surface_created = !had_surface && self.surface.is_valid();
                surface_destroyed = had_surface && !self.surface.is_valid();
                surface_replaced = (generation != self.surface.generation_id() || control_changed) && self.surface.is_valid();
                if surface_replaced {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.surface_sequence_id = fields.surface_sequence_id.wrapping_add(1);
                }
                if always_changed {
                    let always = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_always_consume_system_bars;
                    attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).always_consume_system_bars = always;
                    dispatch_insets = true;
                }
                if self.update_caption_insets()? { dispatch_insets = true; }
                if dispatch_insets || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_system_ui_visibility
                    != attach.system_ui_visibility.load(Ordering::Relaxed)
                    || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply_insets_requested {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_system_ui_visibility =
                        attach.system_ui_visibility.load(Ordering::Relaxed);
                    self.dispatch_apply_insets(host)?;
                    dispatch_insets = true;
                }
                if surface_created {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).full_redraw_needed = true;
                    self.previous_transparent_region.get().expect("original Region assigned").lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).set_empty();
                    if self.current_renderer().is_some() {
                        hw_initialized = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .initialize(Some(&self.surface))?;
                        if hw_initialized && !host.view().requests_transparent_regions() {
                            self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.allocate_buffers();
                        }
                    }
                } else if surface_destroyed {
                    self.reset_scroll_for_destroyed_surface()?;
                    if self.is_hardware_enabled() {
                        self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.destroy()?;
                    }
                } else if (surface_replaced || surface_size_changed || update_surface) && !self.has_taken_surface_holder()
                    && self.current_renderer().is_some() && self.surface.is_valid() {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).full_redraw_needed = true;
                    self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.update_surface(Some(&self.surface))?;
                }
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drag_resizing != drag {
                    if drag { return Err(unpaired("Root actual startDragResizing/backdrop consumer")); }
                    self.end_drag_resizing()?;
                }
                if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_mt_renderer {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.canvas_offset_x, fields.canvas_offset_y) = if drag { (fields.win_frame.left, fields.win_frame.top) } else { (0, 0) };
                }
                Ok::<_, CallbackFailure>(())
            })();
            if native_trace_client::is_tag_enabled(1 << 3) { native_trace_client::trace_end(1 << 3); }
            if let Err(error) = result {
                if !native_binder_death::is_remote_callback_failure(&error) { return Err(error); }
            }
            let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame;
            {
                let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.window_left = frame.left; fields.window_top = frame.top;
            }
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.width != frame.width() || fields.height != frame.height() {
                    fields.width = frame.width(); fields.height = frame.height();
                }
            }
            if self.has_taken_surface_holder() { return Err(unpaired("Root actual SurfaceHolder frame and Surface callbacks")); }
            let renderer = self.current_renderer();
            if let Some(renderer) = renderer.filter(|renderer| renderer.is_enabled()) {
                let (width, height, setup) = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.width, fields.height, fields.needs_renderer_setup)
                };
                if hw_initialized || width != renderer.width() || height != renderer.height() || setup {
                    let insets = *lp.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    renderer.setup(width, height, attach, Some(&insets))?;
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).needs_renderer_setup = false;
                }
            }
            let can_measure = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                !fields.stopped || fields.report_next_draw
            };
            if can_measure {
                let (width, height) = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.width, fields.height)
                };
                if width != host.view().measured_width() || height != host.view().measured_height()
                    || dispatch_insets || updated_configuration {
                    let mut width_spec = Self::root_measure_spec(width, lp.width.load(Ordering::Relaxed), lp.private_flags.load(Ordering::Relaxed));
                    let mut height_spec = Self::root_measure_spec(height, lp.height.load(Ordering::Relaxed), lp.private_flags.load(Ordering::Relaxed));
                    self.perform_measure(width_spec, height_spec)?;
                    let mut measured_width = host.view().measured_width();
                    let mut measured_height = host.view().measured_height();
                    let mut again = false;
                    let horizontal = *lp.horizontal_weight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if horizontal > 0.0 {
                        let root_width = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width;
                        measured_width = measured_width.wrapping_add((root_width.wrapping_sub(measured_width) as f32 * horizontal) as i32);
                        width_spec = MeasureSpec::make(measured_width, MeasureSpec::EXACTLY); again = true;
                    }
                    let vertical = *lp.vertical_weight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if vertical > 0.0 {
                        let root_height = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).height;
                        measured_height = measured_height.wrapping_add((root_height.wrapping_sub(measured_height) as f32 * vertical) as i32);
                        height_spec = MeasureSpec::make(measured_height, MeasureSpec::EXACTLY); again = true;
                    }
                    if again { self.perform_measure(width_spec, height_spec)?; }
                    *layout_requested = true;
                }
            }
        } else {
            self.maybe_handle_window_move(|| self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame)?;
        }
        self.finish_traversal_draw(owned, host, visibility, visibility_changed, attributes_changed,
            *layout_requested, computes_internal, relayout_result, surface_size_changed,
            surface_created, surface_destroyed, surface_replaced, cancel_draw, cancel_reason,
            sync_request, insets_pending)
    }
    // Same original suffix locals and normal/error partial state, not a new
    // traversal state owner or a deferred snapshot of live Root fields.
    #[allow(clippy::too_many_arguments)]
    unsafe fn finish_traversal_draw(&self, owned: &RootOwned, host: &ViewReference, visibility: i32,
        visibility_changed: bool, attributes_changed: bool, layout_requested: bool,
        computes_internal: bool, relayout_result: i32, size_changed: bool,
        surface_created: bool, surface_destroyed: bool, surface_replaced: bool,
        mut cancel_draw: bool, mut cancel_reason: Option<&str>, sync_request: bool,
        insets_pending: bool)
        -> Result<(), CallbackFailure> {
        let lp = self.window_attributes.attributes();
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_measure_deferred {
            let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame;
            self.perform_measure(MeasureSpec::make(frame.width(), MeasureSpec::EXACTLY),
                MeasureSpec::make(frame.height(), MeasureSpec::EXACTLY))?;
        }
        let check_draw = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.relayout_requested && fields.check_if_can_draw
        };
        if check_draw {
            let window = self.window.get().expect("original W assigned").as_binder();
            match self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .cancel_draw_status(Some(&window)) {
                Ok(cancel) => { cancel_draw = cancel; cancel_reason = Some("wm_sync"); },
                Err(status) => {
                    let error = native_binder_failure_sdk::status_to_callback_failure(status);
                    if !native_binder_death::is_remote_callback_failure(&error) { return Err(error); }
                }
            }
        }
        if size_changed || surface_replaced || surface_created || attributes_changed
            || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_bounding_insets_changed {
            self.prepare_surfaces()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_bounding_insets_changed = false;
        }
        let did_layout = layout_requested && {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.stopped || fields.report_next_draw
        };
        let global_layout = did_layout || attach.recompute_global_attributes.load(Ordering::Relaxed);
        if did_layout {
            let (width, height) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.width, fields.height)
            };
            self.perform_layout(lp, width, height)?;
            if host.view().requests_transparent_regions() {
                return Err(unpaired("Root actual gatherTransparentRegion/location/SurfaceControl hint"));
            }
        }
        let used_transaction = if surface_created {
            self.notify_surface_state(0)?; true
        } else if surface_replaced {
            self.notify_surface_state(1)?; true
        } else {
            if surface_destroyed { self.notify_surface_state(2)?; }
            false
        };
        if used_transaction { let _applied = self.apply_transaction_on_draw(&self.transaction)?; }
        if global_layout {
            attach.recompute_global_attributes.store(false, Ordering::Relaxed);
            self.with_observer_read(owned, |observer| observer.dispatch_on_global_layout())?;
        }
        self.report_internal_insets(owned, computes_internal, insets_pending)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first {
            if ALWAYS_ASSIGN_FOCUS.load(Ordering::Relaxed)
                || !attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode {
                let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
                if let Some(view) = view {
                    if !view.rooted()?.allocation()?.has_focus() {
                        self.live_view()?.allocation()?.restore_default_focus()?;
                    }
                }
            } else if let Some(focused) = self.live_view()?.find_focus()? {
                if focused.allocation()?.inherited_group().map_or(false,
                    |group| group.descendant_focusability() == 0x40000) {
                    focused.allocation()?.restore_default_focus()?;
                }
            }
        }
        let visible = visibility == 0;
        let changed_visibility = (visibility_changed || self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).first) && visible;
        if changed_visibility { self.maybe_fire_accessibility_window_state_changed_event()?; }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.first = false; fields.will_draw_soon = false;
            fields.new_surface_needed = false; fields.view_visibility = visibility;
        }
        let window_focus = attach.has_window_focus.load(Ordering::Relaxed) && visible;
        self.ime_focus_controller.get().expect("original ImeFocusController assigned")
            .on_traversal(window_focus, &self.window_attributes)?;
        if relayout_result & 1 != 0 { self.report_next_draw("first_relayout"); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).check_if_can_draw = sync_request || cancel_draw;
        let cancel_predraw = self.with_observer_read(owned, |observer| observer.dispatch_on_pre_draw())?;
        let cancel_and_redraw = cancel_predraw || (cancel_draw && self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).drew_once_for_sync);
        self.window_diag("traversal.draw_gate", format_args!(
            "visible={visible} cancel_predraw={cancel_predraw} cancel_draw={cancel_draw} cancel_and_redraw={cancel_and_redraw}"), None);
        if !cancel_and_redraw {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_surface_sync_group.is_some() {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_buffer = true;
            }
            self.create_sync_if_needed()?;
            let wm_sync = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wms_request_sync_group.is_some();
            self.notify_draw_started(wm_sync)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drew_once_for_sync = true;
            let sync = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_buffer;
            let group = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_surface_sync_group.clone();
            if let Some(group) = group.filter(|_| sync) {
                self.update_sync_in_progress_count(&group)?;
                let group = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_surface_sync_group.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.safeguard_overlapping_syncs(&group)?;
            }
        }
        if !visible {
            self.set_traversal_skip_reason("view_not_visible");
            self.dispatch_pending_layout_transitions(false)?;
            let group = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_surface_sync_group.clone();
            if let Some(group) = group { group.mark_sync_ready()?; }
        } else if cancel_and_redraw {
            let mut reason: Vec<u16> = if cancel_predraw { "predraw_" } else { "cancel_" }.to_utf16_vec();
            if cancel_predraw {
                reason.extend(self.with_observer_read(owned, |observer|
                    Ok(observer.last_dispatch_on_pre_draw_canceled_reason()))?
                    .unwrap_or_else(|| "null".to_utf16_vec()));
            } else { reason.extend(cancel_reason.unwrap_or("null").encode_utf16()); }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_perform_traversals_skip_draw_reason = Some(reason);
            self.schedule_traversals()?;
        } else {
            self.dispatch_pending_layout_transitions(true)?;
            if !self.perform_draw(owned)? {
                let group = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_surface_sync_group.clone();
                if let Some(group) = group { group.mark_sync_ready()?; }
            }
        }
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_capture_events.is_some() {
            return Err(unpaired("Root actual notifyContentCaptureEvents live session/event list"));
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.in_traversal = false; fields.relayout_requested = false;
        }
        if !cancel_and_redraw {
            let active = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.report_next_draw = false; fields.last_report_next_draw_reason = None;
                fields.active_surface_sync_group.take()
            };
            drop(active);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_buffer = false;
            let wm = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wms_request_sync_group.clone();
            if let Some(wm) = wm {
                wm.mark_sync_ready()?;
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wms_request_sync_group.take();
                drop(retired);
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wms_request_sync_group_state = 0;
            }
        }
        Ok(())
    }
    unsafe fn report_internal_insets(&self, owned: &RootOwned, computes_internal: bool, insets_pending: bool)
        -> Result<(), CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let mut reported = None;
        let mode;
        if computes_internal {
            let insets = &attach.given_internal_insets;
            insets.reset();
            // The same final object, with no Root/AttachInfo/Info/Region storage
            // loan across the real listener or its retained failure readout.
            self.with_observer_read(owned, |observer| observer.dispatch_on_compute_internal_insets(insets))?;
            let non_empty = !insets.is_empty();
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .has_non_empty_given_internal_insets = non_empty;
            if insets_pending || !self.last_given_insets.equals(insets) {
                // Original comparison baseline commits BEFORE translation/IPC.
                // A translation or send failure does not roll this state back.
                self.last_given_insets.set(insets);
                let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .translator.clone();
                if translator.is_some() {
                    return Err(unpaired("Root scaled internal Insets Translator retained buffers"));
                }
                reported = Some((insets.content_insets(), insets.visible_insets(),
                    insets.touchable_region()));
            }
            mode = insets.touchable_insets();
        } else { mode = 3; } // Original TOUCHABLE_INSETS_REGION without computation.
        let explicit_region = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.touchable_region.is_some() || fields.previous_touchable_region.is_some()
        };
        if explicit_region {
            // No admitted setTouchableRegion producer in this IME hierarchy.
            // Do not fake a union, clear, or successful future explicit region.
            return Err(unpaired("Root actual setTouchableRegion/setInsets/clearTouchableRegion"));
        }
        if let Some((content, visible, region)) = reported {
            let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = self.window.get().expect("original W assigned").as_binder();
            if let Err(status) = session.set_insets_status(Some(&window), mode,
                Some(content), Some(visible), Some(region)) {
                let failure = native_binder_failure_sdk::status_to_callback_failure(status);
                return Err(if native_binder_death::is_remote_callback_failure(&failure) {
                    native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure)
                } else { failure });
            }
        }
        Ok(())
    }
    unsafe fn dispatch_pending_layout_transitions(&self, _start: bool) -> Result<(), CallbackFailure> {
        let has_transitions = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_transitions.as_ref().map_or(false, |transitions| !transitions.is_empty());
        if has_transitions { return Err(unpaired("Root actual LayoutTransition start/end-changing live dispatch")); }
        Ok(())
    }
    pub(super) unsafe fn maybe_fire_accessibility_window_state_changed_event(&self) -> Result<(), CallbackFailure> {
        if self.window_attributes.attributes().window_type.load(Ordering::Relaxed) == 2005 { return Ok(()); }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view { view.rooted()?.allocation()?.send_accessibility_event(32)?; }
        Ok(())
    }
}
