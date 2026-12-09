// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original performTraversals consumers. No separate traversal authority or
//! copied hierarchy/configuration lives here; storage borrows end before virtual calls.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
thread_local! {
    // Original ViewRootImpl.sRunQueues, not one queue per Root.
    static RUN_QUEUE: std::cell::RefCell<Option<crate::native_view::HandlerActionQueueLease>> = std::cell::RefCell::new(None);
}

pub(super) fn get_run_queue() -> Result<crate::native_view::HandlerActionQueueLease, CallbackFailure> {
    let existing = RUN_QUEUE.with(|slot| slot.borrow().clone());
    if let Some(queue) = existing { return Ok(queue); }
    // Original static thread-local owner; no Root or View owns this queue.
    let queue = crate::native_view::HandlerActionQueue::new();
    let prepared = queue.rooted()?;
    Ok(RUN_QUEUE.with(|slot| slot.borrow_mut().get_or_insert_with(|| prepared.clone()).clone()))
}

struct CompatBackCallback { root: Weak<ViewRootImpl> }
impl crate::native_window_on_back_invoked_dispatcher::BackCallback for CompatBackCallback {
    fn retain_activity(&self) -> Result<SourceLease, CallbackFailure> {
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.source_reference()
    }
    fn is_animation_callback(&self) -> bool { false }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let _source = self.retain_activity()?;
        // Like the existing Activity/IMS method-reference conversion, this is
        // the real Native callback allocation/type, not a Java lambda class or
        // the Root's identity substituted for its separate callback object.
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("active compat callback enclosing Root");
        root.send_back_key_event(0).and_then(|()| root.send_back_key_event(1))
    }
}

impl ViewRootImpl {
    /// Borrow final Ai.O from this already accepted Root at an original read.
    /// Each operation selects after preceding callbacks, without a new root.
    /// # Safety
    /// `owned` is this same Root and original UI owner; the operation obeys
    /// its original callback/field rules with no storage loan across callbacks.
    pub(super) unsafe fn with_observer_read<R>(&self, owned: &RootOwned,
        operation: impl FnOnce(&crate::native_view_tree_observer::ObserverRead<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        debug_assert!(std::ptr::eq(self, Arc::as_ptr(owned)));
        let observer = owned.0.observer.get().expect("original AttachInfo observer accepted");
        let read = observer.read()?;
        operation(&read)
    }
    unsafe fn prepare_traversal_layout_params(&self, host: &ViewReference,
        params: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        let params = params.attributes();
        if host.view().requests_transparent_regions()
            && !crate::native_graphics_pixel_format::format_has_alpha(params.format.load(Ordering::Relaxed)) {
            params.format.store(-3, Ordering::Relaxed);
        }
        Self::adjust_layout_params_for_compatibility(params);
        self.control_insets_for_compatibility(params)?;
        let appearance = params.insets_flags.appearance.load(Ordering::Relaxed);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .dispatched_system_bar_appearance != appearance {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .dispatched_system_bar_appearance = appearance;
            self.live_view()?.allocation()?.on_system_bar_appearance_changed(appearance)?;
        }
        Ok(())
    }
    unsafe fn register_compat_on_back_invoked_callback(&self) -> Result<(), CallbackFailure> {
        let callback: Arc<dyn crate::native_window_on_back_invoked_dispatcher::BackCallback> =
            Arc::new(CompatBackCallback { root: self.same.clone() });
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compat_on_back_invoked_callback.replace(callback.clone());
        drop(previous);
        if self.on_back_invoked_dispatcher.get().expect("original BackDispatcher assigned")
            .has_ime_dispatcher() {
            native_log_println::println(3, &"ViewRootImpl".to_utf16_vec(),
                &"Skip registering CompatOnBackInvokedCallback on IME dispatcher".to_utf16_vec());
            return Ok(());
        }
        self.on_back_invoked_dispatcher.get().expect("original BackDispatcher assigned")
            .register_compat_callback(callback)
    }
    unsafe fn send_back_key_event(&self, action: i32) -> Result<(), CallbackFailure> {
        let when = native_handler_runtime::uptime_millis() as i64;
        let event = crate::native_key_event::KeyEvent::new(when, when, action, 4,
            0, 0, -1, 0, 8 | 64, 0x101);
        self.enqueue_input_event(crate::native_input_event::InputEventReference::new(event), None, 0, false)
    }
    pub(super) unsafe fn ensure_touch_mode_locally(&self, owned: &RootOwned, in_touch_mode: bool)
        -> Result<bool, CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode == in_touch_mode {
            return Ok(false);
        }
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode = in_touch_mode;
        self.with_observer_read(owned, |observer| observer.dispatch_on_touch_mode_changed(in_touch_mode))?;
        if in_touch_mode {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
            if let Some(view) = view {
                if view.rooted()?.allocation()?.has_focus() {
                    if let Some(focused) = self.live_view()?.find_focus()? {
                        if !focused.view().is_focusable_in_touch_mode() {
                            let result = (|| {
                                let mut parent = focused.view().parent()?;
                                while let Some(current) = parent {
                                    let Some(view) = current.field_view() else { break; };
                                    let source = view.reference()?;
                                    let allocation = source.allocation()?;
                                    let Some(group) = allocation.inherited_group() else { break; };
                                    if group.descendant_focusability() == 0x40000
                                        && view.is_focusable_in_touch_mode() {
                                        return allocation.request_focus(130, None);
                                    }
                                    if view.is_root_namespace() { break; }
                                    parent = view.parent()?;
                                }
                                focused.view().clear_focus_internal(true, false)?;
                                Ok(true)
                            })();
                            return result;
                        }
                    }
                }
            }
            Ok(false)
        } else {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
            if let Some(view) = view {
                if view.rooted()?.allocation()?.has_focus() {
                    let focused = self.live_view()?.find_focus()?;
                    let Some(focused) = focused else { return Ok(false); };
                    let Some(group) = focused.allocation()?.inherited_group() else { return Ok(false); };
                    if group.descendant_focusability() != 0x40000 { return Ok(false); }
                }
                return self.live_view()?.allocation()?.restore_default_focus();
            }
            Ok(false)
        }
    }
    unsafe fn execute_run_queue_actions(&self, owned: &RootOwned) -> Result<(), CallbackFailure> {
        let queue = get_run_queue()?;
        // The same AttachInfo H identity, carrying this already accepted Root
        // source for messages escaping to that original Handler queue.
        let read = queue.read();
        read.execute_actions(Some(&owned.outward_handler()))
    }
    pub(super) unsafe fn perform_traversals(&self, owned: &RootOwned, diagnostic_first: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_perform_traversals_skip_draw_reason = None;
        let host = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let added = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added;
        if host.is_none() || !added {
            self.set_traversal_skip_reason(if host.is_none() { "no_host" } else { "not_added" });
            return Ok(());
        }
        if diagnostic_first { self.window_diag("first.host_root.enter", format_args!(""), None); }
        let host = host.expect("checked original mView").rooted()?;
        if diagnostic_first { self.window_diag("first.host_root.return", format_args!(""), None); }
        let paused = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).num_paused_for_sync;
        if paused > 0 {
            if native_trace_client::is_tag_enabled(1 << 3) {
                native_trace_client::instant(1 << 3, Some(&format!("performTraversals#mNumPausedForSync={paused}")));
            }
            self.set_traversal_skip_reason("paused_for_sync");
            return Ok(());
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.in_traversal = true; fields.will_draw_soon = true;
        }
        if diagnostic_first { self.window_diag("first.prepare.enter", format_args!(""), None); }
        let lp = self.window_attributes.attributes();
        let visibility = self.host_visibility();
        let visibility_changed = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.first && (fields.view_visibility != visibility || fields.new_surface_needed || fields.app_visibility_changed)
        };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_visibility_changed = false;
        let user_visibility_changed = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.first && (fields.view_visibility == 0) != (visibility == 0)
        };
        let optimize_measure = lp.private_flags.load(Ordering::Relaxed) & (1 << 9) != 0;
        let mut params: Option<WindowAttributesReference> = None;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let supports_screen = crate::native_display_manager_global::display_compatibility_info(&display)?.supports_screen();
        if supports_screen == self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_in_compat_mode {
            params = Some(self.window_attributes.clone());
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.full_redraw_needed = true; fields.layout_requested = true;
            if fields.last_in_compat_mode {
                lp.private_flags.fetch_and(!128, Ordering::Relaxed); fields.last_in_compat_mode = false;
            } else {
                lp.private_flags.fetch_or(128, Ordering::Relaxed); fields.last_in_compat_mode = true;
            }
        }
        let mut size_may_change = false;
        let (mut desired_width, mut desired_height);
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first {
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.full_redraw_needed = true; fields.layout_requested = true;
            }
            let configuration = self.configuration_reference()?;
            (desired_width, desired_height) = self.desired_window_size(lp)?;
            {
                let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.use_32_bit_drawing_cache = true; fields.window_visibility = visibility;
            }
            attach.recompute_global_attributes.store(false, Ordering::Relaxed);
            self.last_configuration_from_resources.set_to(&configuration.snapshot());
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_system_ui_visibility =
                attach.system_ui_visibility.load(Ordering::Relaxed);
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_layout_direction_initial == 2 {
                host.set_layout_direction(if configuration.snapshot().screen_layout & 0xc0 == 0x80 { 1 } else { 0 })?;
            }
            if diagnostic_first {
                self.window_diag("first.prepare.return", format_args!(""), None);
                self.window_diag("first.attach_insets.enter", format_args!(""), None);
            }
            host.with_read(|read| host.allocation()?.dispatch_attached_to_window(attach, 0, read))?;
            self.with_observer_read(owned, |observer| observer.dispatch_on_window_attached_change(true))?;
            self.dispatch_apply_insets(&host)?;
            if diagnostic_first { self.window_diag("first.attach_insets.return", format_args!(""), None); }
            if !self.on_back_invoked_dispatcher.get().expect("original BackDispatcher assigned")
                .is_on_back_invoked_callback_enabled()? {
                self.register_compat_on_back_invoked_callback()?;
            }
        } else {
            if diagnostic_first { self.window_diag("first.prepare.return", format_args!("first_branch=false"), None); }
            let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame;
            (desired_width, desired_height) = (frame.width(), frame.height());
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if desired_width != fields.width || desired_height != fields.height {
                fields.full_redraw_needed = true; fields.layout_requested = true; size_may_change = true;
            }
        }
        if diagnostic_first { self.window_diag("first.visibility_runqueue.enter", format_args!(""), None); }
        if visibility_changed {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_visibility = visibility;
            host.with_read(|read| host.allocation()?.dispatch_window_visibility_changed(visibility, Some(read)))?;
            self.with_observer_read(owned, |observer| observer.dispatch_on_window_visibility_change(visibility))?;
            if user_visibility_changed { host.with_read(|read| host.allocation()?.dispatch_visibility_aggregated(visibility == 0, Some(read)))?; }
            if visibility != 0 || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).new_surface_needed {
                self.end_drag_resizing()?; self.destroy_root_hardware_resources()?;
            }
        }
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_visibility != 0 {
            host.view().clear_accessibility_focus()?;
        }
        self.execute_run_queue_actions(owned)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first {
            let added_touch_mode = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added_touch_mode;
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode = !added_touch_mode;
            self.ensure_touch_mode_locally(owned, added_touch_mode)?;
        }
        if diagnostic_first {
            self.window_diag("first.visibility_runqueue.return", format_args!(""), None);
            self.window_diag("first.measure_attributes.enter", format_args!(""), None);
        }
        let mut layout_requested = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.layout_requested && (!fields.stopped || fields.report_next_draw)
        };
        if layout_requested {
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first
                && (lp.width.load(Ordering::Relaxed) == -2 || lp.height.load(Ordering::Relaxed) == -2) {
                size_may_change = true;
                (desired_width, desired_height) = self.desired_window_size(lp)?;
            }
            let resources = self.live_view_resources()?;
            size_may_change |= self.measure_hierarchy(&host, lp, &resources, desired_width, desired_height, optimize_measure)?;
        }
        if self.collect_view_attributes()? { params = Some(self.window_attributes.clone()); }
        let report_attributes = std::mem::take(&mut attach.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).force_report_new_attributes);
        if report_attributes {
            params = Some(self.window_attributes.clone());
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first
            || attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_visibility_changed {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_visibility_changed = false;
            let mut resize = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).soft_input_mode & 0xf0;
            if resize == 0 {
                let count = self.attach_scroll_containers.size();
                for index in 0..count {
                    // Original fixed N with a live get(i) at each iteration. Select the
                    // actual View under the list lock; all calls run after unlocking.
                    let view = self.attach_scroll_containers.get(index)?.rooted()?;
                    if view.view().is_shown()? { resize = 0x10; }
                }
                if resize == 0 { resize = 0x20; }
                let old = lp.soft_input_mode.load(Ordering::Relaxed);
                if old & 0xf0 != resize { lp.soft_input_mode.store((old & !0xf0) | resize, Ordering::Relaxed); params = Some(self.window_attributes.clone()); }
            }
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply_insets_requested {
            self.dispatch_apply_insets(&host)?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_requested {
                let resources = self.live_view_resources()?;
                size_may_change |= self.measure_hierarchy(&host, lp, &resources, desired_width, desired_height, optimize_measure)?;
            }
        }
        if layout_requested { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_requested = false; }
        if diagnostic_first {
            self.window_diag("first.measure_attributes.return", format_args!("requested={layout_requested}"), None);
            self.window_diag("first.finish_layout_draw.enter", format_args!(""), None);
        }
        let mut should_resize = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            layout_requested && size_may_change && (fields.width != host.view().measured_width() || fields.height != host.view().measured_height()
                || (lp.width.load(Ordering::Relaxed) == -2 && fields.win_frame.width() < desired_width && fields.win_frame.width() != fields.width)
                || (lp.height.load(Ordering::Relaxed) == -2 && fields.win_frame.height() < desired_height && fields.win_frame.height() != fields.height))
        };
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            should_resize |= fields.drag_resizing && fields.pending_drag_resizing;
        }
        let computes_internal = self.with_observer_read(owned, |observer| Ok(observer.has_compute_internal_insets_listeners()))?
            || attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_non_empty_given_internal_insets;
        // Original comparison baseline precedes params preparation and its
        // onSystemBarAppearanceChanged virtual callback.
        let surface_generation_id = self.surface.generation_id();
        let attributes_changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = fields.window_attributes_changed;
            if changed { fields.window_attributes_changed = false; params = Some(self.window_attributes.clone()); }
            changed
        };
        if let Some(params) = &params {
            self.prepare_traversal_layout_params(&host, params)?;
        }
        // The remaining relayout/measure/layout/first-frame suffix is maintained
        // in this same owner, with the actual mutable outputs and callback roots.
        let result = self.finish_traversal(owned, &host, visibility, visibility_changed, should_resize, computes_internal,
            attributes_changed, params.as_ref(), &mut layout_requested, surface_generation_id);
        if diagnostic_first { self.window_diag("first.finish_layout_draw.return", format_args!("ok={}", result.is_ok()), result.as_ref().err()); }
        result
    }
    pub(super) fn set_traversal_skip_reason(&self, reason: &str) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_perform_traversals_skip_draw_reason =
            Some(reason.to_utf16_vec());
    }
    unsafe fn live_view_resources(&self) -> Result<native_system_resources_client::Resources, CallbackFailure> {
        self.live_view()?.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    unsafe fn desired_window_size(&self, lp: &WindowAttributes) -> Result<(i32, i32), CallbackFailure> {
        if matches!(lp.window_type.load(Ordering::Relaxed), 2041 | 2011 | 2020) {
            // Both original traversal branches allocate a fresh, local Point.
            // Query this Root's current same Display, not mWinFrame or a new
            // Global/DisplayInfo lookup policy. No storage loan spans the owner.
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut size = (0, 0);
            crate::native_display_manager_global::display_real_size(&display, &mut size)?;
            return Ok(size);
        }
        let frame = if lp.width.load(Ordering::Relaxed) == -2 || lp.height.load(Ordering::Relaxed) == -2 {
            self.window_bounds_inset_system_bars()?
        } else { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).win_frame };
        Ok((frame.width(), frame.height()))
    }
    pub(super) unsafe fn dispatch_apply_insets(&self, host: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(1 << 3, Some("dispatchApplyInsets"));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .apply_insets_requested = false;
        let mut insets = self.window_insets(true)?;
        let cutout_mode = self.window_attributes.attributes().layout_in_display_cutout_mode
            .load(Ordering::Relaxed);
        if cutout_mode != 3 && cutout_mode != 1 {
            insets = Arc::new(insets.consume_display_cutout());
        }
        host.with_read(|read| host.allocation()?.dispatch_apply_window_insets(Some(insets.clone()), Some(read)))?;
        let _all_insets = insets.get_insets(-1);
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_capture_manager.is_some() {
            return Err(unpaired("AttachInfo actual ContentCapture insets event"));
        }
        // Original trace normal tail, not finally on dispatch/event failure.
        native_trace_client::trace_end(1 << 3);
        Ok(())
    }

    /// # Safety
    /// Same Root UI/hierarchy owner, retaining its actual Context/Resources and
    /// component/code through the virtual getter and any original failure release.
    /// The sole consumer is the original unsafe traversal's desired_window_size.
    pub(super) unsafe fn window_bounds_inset_system_bars(&self) -> Result<crate::native_rect::Rect, CallbackFailure> {
        let mut bounds = self.configuration_reference()?.snapshot().window.bounds;
        let insets = self.insets_controller.get().expect("original InsetsController assigned")
            .state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_insets(bounds, 519, false);
        bounds.inset(insets);
        Ok(bounds)
    }
}
