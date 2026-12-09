// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original input-stage gates, the system-Dialog key path and Home pointer
//! dispatch. setView never replays input; non-admitted positive consumers retain
//! explicit boundaries rather than silently dropping or handling their event.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use input_queue::{QueuedInputEvent, RESYNTHESIZED, UNHANDLED};
use crate::native_input_event::{InputEvent, InputEventReference};
use crate::native_key_event::KeyEvent;
use crate::native_motion_event::MotionEvent;
use window_focus::unpaired;

impl ViewRootImpl {
    pub(super) unsafe fn verify_input_event_if_instrumented(&self, _event: &InputEventReference)
        -> Result<(), CallbackFailure> {
        if self.input_event_consistency_verifier.is_none() { return Ok(()); }
        native_trace_client::trace_begin(8, Some("verifyEventConsistency"));
        let result = Err(unpaired("eng Root verifier.onInputEvent: event validation is not implemented"));
        native_trace_client::trace_end(8);
        result
    }
    pub(super) unsafe fn pre_dispatch_unhandled_key(&self, event: &KeyEvent)
        -> Result<(), CallbackFailure> {
        self.pre_dispatch_root_key(event)
    }
    pub(super) unsafe fn process_native_pre_ime_input(&self, _stage: &input_stage::InputStage,
        q: &Arc<QueuedInputEvent>) -> Result<i32, CallbackFailure> {
        let event = q.event()?;
        if let Some(key) = event.event().as_any().downcast_ref::<KeyEvent>() {
            if key.key_code() == 4 && self.on_back_invoked_dispatcher.get()
                .expect("original Back dispatcher assigned").is_on_back_invoked_callback_enabled()? {
                return self.dispatch_back_key(key);
            }
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_queue.is_some() {
                return Err(unpaired("NativePreImeInputStage actual taken InputQueue send/completion is not implemented"));
            }
        }
        Ok(0) // Original non-key / absent InputQueue FORWARD, not a fabricated handling result.
    }

    unsafe fn dispatch_back_key(&self, event: &KeyEvent) -> Result<i32, CallbackFailure> {
        let dispatcher = self.on_back_invoked_dispatcher.get().expect("original Back dispatcher assigned");
        let Some(callback) = dispatcher.get_top_callback() else { return Ok(2); };
        if callback.is_animation_callback() {
            let _source = callback.retain_activity()?;
            match event.action() {
                0 if event.repeat_count() == 0 => callback.on_back_started(
                    crate::native_window_on_back_invoked_dispatcher::BackEvent {
                        touch_x: 0.0, touch_y: 0.0, progress: 0.0, swipe_edge: 0,
                    })?,
                1 if event.is_canceled() => callback.on_back_cancelled()?,
                1 => { callback.on_back_invoked()?; return Ok(1); }
                _ => {}
            }
        } else if event.action() == 1 {
            if !event.is_canceled() {
                let _source = callback.retain_activity()?;
                callback.on_back_invoked()?;
                return Ok(1);
            }
            let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
            native_log_println::println(3, &tag,
                &"Skip onBackInvoked(), reason: keyEvent.isCanceled=true".to_utf16_vec());
        }
        Ok(2)
    }
    pub(super) unsafe fn process_view_pre_ime_input(&self, q: &Arc<QueuedInputEvent>)
        -> Result<i32, CallbackFailure> {
        let event=q.event()?;
        if let Some(key)=event.event().as_any().downcast_ref::<KeyEvent>() {
            let view=self.live_view()?;
            return view.allocation()?.dispatch_key_event_pre_ime(key)
                .map(|handled|if handled{1}else{0});
        }
        Ok(0)
    }
    pub(super) unsafe fn process_ime_input(&self, stage: &Arc<input_stage::InputStage>,
        q: &Arc<QueuedInputEvent>) -> Result<i32, CallbackFailure> {
        let event = q.event()?;
        let token = q.clone();
        let stage = stage.clone();
        let callback = Box::new(move |handled| unsafe {
            if handled { stage.finish(token, true) } else { stage.forward(token) }
        });
        let result = self.ime_focus_controller.get().expect("original ImeFocusController assigned")
            .on_process_ime_input_stage(&self.window_attributes, event, callback,
                || self.outward_handler())?;
        // Root owns only the original IMM result -> InputStage result mapping.
        match result {
            -1 => Ok(3), // DISPATCH_IN_PROGRESS -> DEFER.
            0 => Ok(0), // DISPATCH_NOT_HANDLED -> FORWARD.
            1 => Ok(1), // DISPATCH_HANDLED -> FINISH_HANDLED.
            result => Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("Unexpected result={result}").to_utf16_vec()))),
        }
    }
    pub(super) unsafe fn process_early_post_ime_input(&self, q: &Arc<QueuedInputEvent>)
        -> Result<i32, CallbackFailure> {
        let event = q.event()?;
        if let Some(key)=event.event().as_any().downcast_ref::<KeyEvent>() {
            if let Some(tooltip) = self.attach_info.get().expect("original AttachInfo assigned").tooltip_host()? {
                unsafe { tooltip.view().tooltip_key(key)?; }
            }
            if self.check_leaving_touch_mode_key(key)?{return Ok(1);}
            self.fallback_event_handler.get().expect("original fallback handler assigned").pre_dispatch_key_event(key)?;
            if key.action()==0{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_click_tool_type=0;}
            return Ok(0);
        }
        if let Some(motion) = event.event().as_any().downcast_ref::<MotionEvent>() {
            if motion.source() & 2 != 0 { return self.process_early_pointer_event(motion); }
            if matches!(motion.action_masked(), 0 | 8) && motion.source() & 8 != 0 {
                self.ensure_touch_mode(false)?;
            }
        }
        Ok(0) // Original non-pointer motion / neither-key-nor-motion FORWARD.
    }
    unsafe fn process_early_pointer_event(&self, event: &MotionEvent) -> Result<i32, CallbackFailure> {
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        if let Some(translator) = translator { translator.translate_event_in_screen_to_app_window(event); }
        let action = event.action(); // Original unmasked test, not POINTER_DOWN.
        if matches!(action, 0 | 8) { self.ensure_touch_mode(true)?; }
        if action == 0 {
            if let Some(manager) = self.autofill_manager()? { manager.request_hide_fill_ui()?; }
        }
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if action == 0 {
            if let Some(tooltip) = attach.tooltip_host()? {
                unsafe { tooltip.view().hide_tooltip()?; }
            }
        }
        let scroll = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cur_scroll_y;
        if scroll != 0 { event.offset_location(0.0, scroll as f32); }
        if event.is_touch_event() {
            let point = event.point(0)?;
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.last_touch_point = [point.raw_x, point.raw_y];
                fields.last_touch_source = event.source();
            }
            if event.action_masked() == 1 {
                let tool = event.point(event.action_index())?.tool_type;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_click_tool_type = tool;
            }
        }
        Ok(0)
    }
    pub(super) unsafe fn process_native_post_ime_input(&self, _stage: &input_stage::InputStage,
        _q: &Arc<QueuedInputEvent>) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_queue.is_some() {
            return Err(unpaired("NativePostImeInputStage actual taken InputQueue send/completion is not implemented"));
        }
        Ok(0)
    }
    pub(super) unsafe fn process_view_post_ime_input(&self, stage: &input_stage::InputStage,
        q: &Arc<QueuedInputEvent>) -> Result<i32, CallbackFailure> {
        let event=q.event()?;
        if let Some(key)=event.event().as_any().downcast_ref::<KeyEvent>(){
            if self.pre_view_dispatch_root_key(key)?{return Ok(1);}
            let view=self.live_view()?;
            if view.allocation()?.dispatch_key_event(key)?{return Ok(1);}
            if stage.should_drop_input_event(q)?{return Ok(2);}
            if self.dispatch_root_unhandled_key(key)?{return Ok(1);}
            let mut group_direction=0;
            if key.action()==0 && key.key_code()==61 {
                if key.has_modifiers(0x1000)?{group_direction=2;}
                else if key.has_modifiers(0x1001)?{group_direction=1;}
            }
            if key.action()==0 && !key.has_no_modifiers() && key.repeat_count()==0
                && !KeyEvent::is_modifier_key(key.key_code()) && group_direction==0 {
                if view.allocation()?.dispatch_key_shortcut_event(key)? { return Ok(1); }
                if stage.should_drop_input_event(q)? { return Ok(2); }
            }
            if self.fallback_event_handler.get().expect("original fallback handler assigned").dispatch_key_event(key)?{return Ok(1);}
            if stage.should_drop_input_event(q)?{return Ok(2);}
            if key.action()==0 {
                if group_direction!=0{return Err(unpaired("same original Root keyboard-group focus navigation"));}
                if self.perform_focus_navigation(&view, key)? { return Ok(1); }
            }
            return Ok(0);
        }
        if let Some(motion) = event.event().as_any().downcast_ref::<MotionEvent>() {
            if motion.source() & 2 != 0 { return self.process_view_pointer_event(motion); }
            if motion.action() == 8 && motion.source() & 0x0040_0000 != 0 {
                return Ok(i32::from(self.live_view()?.dispatch_generic_motion(motion)?));
            }
            return Err(unpaired("ViewPostImeInputStage actual trackball/generic dispatch"));
        }
        Ok(0)
    }
    unsafe fn process_view_pointer_event(&self, event: &MotionEvent) -> Result<i32, CallbackFailure> {
        let mut handled = self.handwriting_initiator.get().expect("original final initiator assigned")
            .on_touch_event(event)?;
        if handled {
            let tool = event.point(event.action_index())?.tool_type;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_click_tool_type = tool;
        }
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        {
            let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.unbuffered_dispatch_requested = false;
            fields.handling_pointer_event = true;
        }
        if !handled { handled = self.live_view()?.dispatch_pointer_event(event)?; }
        unsafe { self.maybe_update_pointer_icon(event)?; }
        unsafe { self.maybe_update_tooltip(event)?; }
        // The original body has no finally: a failed callback preserves the
        // earlier handling/request flags and does not execute this suffix.
        let requested = {
            let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.handling_pointer_event = false;
            fields.unbuffered_dispatch_requested
        };
        let consume_now = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if requested && !fields.unbuffered_input_dispatch {
                fields.unbuffered_input_dispatch = true;
                fields.consume_batched_scheduled
            } else { false }
        };
        if consume_now { self.schedule_consume_batched_input_immediately()?; }
        Ok(if handled { 1 } else { 0 })
    }
    unsafe fn maybe_update_pointer_icon(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        if event.pointer_count() != 1 { return Ok(()); }
        let stylus = event.is_stylus_pointer()? && event.is_hover_event()
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stylus_pointer_icon_enabled;
        if stylus || event.source() & 0x2002 == 0x2002 {
            let action = event.action_masked();
            if matches!(action, 9 | 10) {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pointer_icon_type = None;
            }
            if action == 10 { return Ok(()); }
            if !unsafe { self.update_pointer_icon(event)? } && action == 7 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pointer_icon_type = None;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn reset_pointer_icon(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pointer_icon_type = None;
        unsafe { self.update_pointer_icon(event)? };
        Ok(())
    }

    unsafe fn update_pointer_icon(&self, event: &MotionEvent) -> Result<bool, CallbackFailure> {
        let point = event.point(0)?;
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let view = view.map(|view| view.rooted()).transpose()?;
        let Some(view) = view.filter(|view| view.view().point_in_view(point.x, point.y, 0.0)) else {
            return Ok(false);
        };
        let icon = unsafe { view.resolve_pointer_icon_type(event)? }.unwrap_or(1); // TYPE_NOT_SPECIFIED
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pointer_icon_type.replace(icon) != Some(icon)
        };
        if changed {
            crate::native_input_manager_global::set_pointer_icon_type(icon)?;
        }
        Ok(true)
    }
    unsafe fn maybe_update_tooltip(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        if event.pointer_count() != 1 || !matches!(event.action_masked(), 9 | 7 | 10) { return Ok(()); }
        let base = self.context.accessibility_constructor_context()?;
        let manager = crate::native_view::context_accessibility_manager(self.context.as_ref(), base)?;
        if manager.is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            && unsafe { crate::native_accessibility_manager::touch_exploration_enabled(manager.borrowed_instance_handle()) }
                .map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            return Ok(());
        }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view {
            unsafe { view.rooted()?.dispatch_tooltip_hover(event)?; }
        }
        Ok(())
    }
    pub(super) unsafe fn process_synthetic_input(&self, q: &Arc<QueuedInputEvent>)
        -> Result<i32, CallbackFailure> {
        q.add_flags(RESYNTHESIZED);
        let event = q.event()?;
        if event.event().as_any().is::<MotionEvent>() {
            let source = event.source();
            if source & 4 != 0 || source & 16 != 0 || source & 0x0020_0000 == 0x0020_0000 {
                return Err(unpaired("SyntheticInputStage actual trackball/joystick/touch-navigation event is not implemented"));
            }
        } else if q.flags() & UNHANDLED != 0 {
            return Err(unpaired("SyntheticInputStage actual unhandled keyboard event is not implemented"));
        }
        Ok(0) // Original event/source gate; no synthesizer was invoked.
    }
    pub(super) unsafe fn is_autofill_ui_showing(&self) -> Result<bool, CallbackFailure> {
        match self.autofill_manager()? {
            Some(manager) => manager.is_autofill_ui_showing(),
            None => Ok(false),
        }
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let Some(view) = view else { return Ok(None); };
        let view = view.rooted()?;
        let allocation = view.allocation()?;
        let Some(group) = allocation.inherited_group() else { return Ok(None); };
        if group.child_count() == 0 { return Ok(None); }
        group.with_child_at(0, |child| {
            let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Original queries this child's Activity Context, not the Decor's
            // Application Context or a new manager allocated in the Root.
            child.inherited_view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .autofill_manager()
        })
    }
    pub(super) unsafe fn dispatch_input_drag_event(&self, _exiting: bool, _x: f32, _y: f32)
        -> Result<(), CallbackFailure> {
        // Receiver registration has no drag replay. A real input drag notification
        // requires original DragEvent.obtain -> H15/H16 -> live View dispatch.
        Err(unpaired("Root actual InputReceiver drag obtain/dispatch is not implemented"))
    }
}
