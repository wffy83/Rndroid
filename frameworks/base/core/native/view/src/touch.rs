// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! View's touch state and its original cached inner Runnables. Resident
//! callbacks point inward; the existing Handler acceptance owns the View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_input_event::InputEvent;
use crate::native_motion_event::MotionEvent;
use crate::native_view_configuration::ViewConfiguration;

pub(super) enum ActionKind { Tap(Mutex<[f32; 2]>), Click, UnsetPressed }
pub(super) struct TouchAction {
    same: Weak<Self>, view: Weak<View>, token: native_handler_runtime::CallbackToken, kind: ActionKind,
}
impl TouchAction {
    fn new(view: &View, kind: ActionKind) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { same: same.clone(), view: view.self_reference.clone(),
            token: native_handler_runtime::CallbackToken::new(), kind })
    }
}
impl QueuedViewAction for TouchAction {
    fn callback_token(&self) -> native_handler_runtime::CallbackToken { self.token }
    fn callback_class_name(&self) -> Option<Vec<u16>> {
        Some(match self.kind { ActionKind::Tap(_) => "android.view.View$CheckForTap",
            ActionKind::Click => "android.view.View$PerformClick",
            ActionKind::UnsetPressed => "android.view.View$UnsetPressedState" }.to_utf16_vec())
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        let action = self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        let view = self.view.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        let source = view.reference()?;
        Ok(Some(QueuedActionRoot::new(action, Some(source.source_lease()))))
    }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(|| construction::unpaired("queued touch callback lost its admitted View"))?;
        let source = view.reference()?;
        let receiver = source.allocation()?;
        match &self.kind {
            ActionKind::Tap(anchor) => {
                view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x02000000;
                let [x, y] = *anchor.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                view.set_pressed_at(receiver.as_ref(), true, x, y)?;
                let delay = ViewConfiguration::long_press_timeout()?.wrapping_sub(ViewConfiguration::tap_timeout());
                // Re-read this same Runnable's anchor after virtual pressed callbacks.
                let [x, y] = *anchor.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                view.check_for_long_click(i64::from(delay), x, y, 3)
            },
            ActionKind::Click => {
                view.record_gesture_classification(receiver.as_ref(), 1)?;
                view.perform_click_internal(receiver.as_ref()).map(|_| ())
            },
            ActionKind::UnsetPressed => receiver.set_pressed(false),
        }
    }
}

impl View {
    #[inline(always)]
    pub(super) fn record_gesture_classification<O: ViewObject + ?Sized>(&self, receiver: &O,
        classification: i32) -> Result<(), CallbackFailure> {
        self.record_gesture_classification_shared(receiver.as_view_object(), classification)
    }
    #[inline(never)]
    fn record_gesture_classification_shared(&self, receiver: &dyn ViewObject,
        classification: i32) -> Result<(), CallbackFailure> {
        if classification != 0 {
            let declaration = self.application_class();
            let name = match &declaration {
                Some(declaration) => declaration.declaration_name()?.as_slice(),
                None => receiver.declaration_name()?,
            };
            crate::native_framework_stats_log_gesture_client::view_touch_gesture_classified(
                &String::from_utf16_lossy(name), classification);
        }
        Ok(())
    }
    unsafe fn set_pressed_at<O: ViewObject + ?Sized>(&self, receiver: &O, pressed: bool, x: f32, y: f32)
        -> Result<(), CallbackFailure> {
        if pressed { receiver.drawable_hotspot_changed(x, y)?; }
        receiver.set_pressed(pressed)
    }
    pub(super) fn remove_tap_callback_in_read(&self, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let pending = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = fields.pending_check_for_tap.clone();
            if pending.is_some() { fields.private_flags &= !0x02000000; }
            pending
        };
        if let Some(pending) = pending { read.remove_queued_action(pending.as_ref())?; }
        Ok(())
    }
    fn remove_tap_callback(&self) -> Result<(), CallbackFailure> {
        self.reference()?.with_read(|read| self.remove_tap_callback_in_read(read))
    }
    pub(super) fn remove_click_callback_in_read(&self, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).perform_click.clone();
        if let Some(pending) = pending { read.remove_queued_action(pending.as_ref())?; }
        Ok(())
    }
    #[inline(always)]
    pub(super) unsafe fn remove_unset_press_callback_in_read<O: ViewObject + ?Sized>(&self,
        receiver: &O, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.remove_unset_press_callback_in_read_shared(receiver.as_view_object(), read)
    }
    #[inline(never)]
    unsafe fn remove_unset_press_callback_in_read_shared(&self,
        receiver: &dyn ViewObject, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let pending = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags & 0x4000 == 0 { return Ok(()); }
            fields.unset_pressed_state.clone()
        };
        if pending.is_some() {
            receiver.set_pressed(false)?;
            // Original field expression is evaluated after setPressed's callbacks.
            let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unset_pressed_state.clone();
            if let Some(pending) = pending { read.remove_queued_action(pending.as_ref())?; }
        }
        Ok(())
    }
    fn has_pending_long_press_callback(&self) -> bool {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_check_for_long_press.clone();
        match (pending, self.attach_info()) {
            (Some(pending), Some(info)) => info.handler.has_callback(pending.callback_token(), None),
            _ => false,
        }
    }
    pub(crate) unsafe fn is_in_scrolling_container(&self) -> Result<bool, CallbackFailure> {
        let mut parent = self.parent()?;
        while let Some(group) = parent.as_ref().and_then(|parent| parent.inherited_group()) {
            let source = group.view().reference()?;
            if source.allocation()?.should_delay_child_pressed_state() { return Ok(true); }
            parent = group.view().parent()?;
        }
        Ok(false)
    }
    pub(super) fn is_accessibility_focused_view_or_host(&self) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2 & 0x04000000 != 0 {
            return Ok(true);
        }
        Ok(self.view_root()?.map_or(false, |root| root.is_accessibility_focused_host(self as *const Self as usize)))
    }
    pub(super) fn filter_touch_for_security(&self, event: &MotionEvent) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x400 == 0 || event.flags() & 1 == 0
    }
    /// Original View superclass dispatch. ViewGroup supplies its own target walk.
    /// # Safety
    /// Same UI receiver/event through all callbacks; no storage guard spans them.
    #[inline(always)]
    pub unsafe fn dispatch_touch_event_super<O: ViewObject + ?Sized>(&self, receiver: &O, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        self.dispatch_touch_event_super_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn dispatch_touch_event_super_shared(&self, receiver: &dyn ViewObject, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        if event.is_target_accessibility_focus() {
            if !self.is_accessibility_focused_view_or_host()? { return Ok(false); }
            event.set_target_accessibility_focus(false);
        }
        if crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier::is_instrumentation_enabled()? {
            return Err(construction::unpaired("View touch-event consistency verifier callbacks"));
        }
        let action = event.action_masked();
        if action == 0 { self.stop_nested_scroll()?; }
        let mut handled = false;
        if receiver.on_filter_touch_event_for_security(event)? {
            if self.is_enabled() && self.handle_scroll_bar_dragging(event)? { handled = true; }
            // This read follows scrollbar handling, as in View.java. The old
            // listener/source survive replacement inside its own callback.
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .touch_listener.clone();
            if let Some(listener) = listener {
                if self.is_enabled() {
                    let source = self.reference()?;
                    let result = listener.on_touch(&source, event);
                    let _guard = (source, listener);
                    if result? { handled = true; }
                }
            }
            if !handled && receiver.on_touch_event(event)? { handled = true; }
        }
        if action == 1 || action == 3 || (action == 0 && !handled) { self.stop_nested_scroll()?; }
        Ok(handled)
    }
    pub(crate) fn point_in_view(&self, x: f32, y: f32, slop: f32) -> bool {
        let bounds = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
        x >= -slop && y >= -slop && x < bounds[2].wrapping_sub(bounds[0]) as f32 + slop
            && y < bounds[3].wrapping_sub(bounds[1]) as f32 + slop
    }

    pub(crate) unsafe fn perform_button_action_on_touch_down(&self, event: &MotionEvent,
        point: [f32; 2]) -> Result<bool, CallbackFailure> {
        use super::generic_motion::{BUTTON_SECONDARY, SOURCE_MOUSE};
        if event.source() & SOURCE_MOUSE != SOURCE_MOUSE || event.button_state() & BUTTON_SECONDARY == 0 {
            return Ok(false);
        }
        unsafe { self.show_context_menu(Some(point))?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x0400_0000;
        Ok(true)
    }

    /// Original View touchscreen body. Conditional tooltip/context-menu and
    /// mouse-scrollbar consumers remain explicitly unimplemented at their gates.
    /// # Safety
    /// Same original UI owner and mutable event; callbacks can reenter/replace fields.
    #[inline(always)]
    pub unsafe fn on_touch_event_super<O: ViewObject + ?Sized>(&self, receiver: &O, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        self.on_touch_event_super_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn on_touch_event_super_shared(&self, receiver: &dyn ViewObject, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        let point = event.point(0)?; let (x, y) = (point.x, point.y);
        let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags;
        let action = event.action();
        let clickable = flags & (0x4000 | 0x200000 | 0x00800000) != 0;
        if flags & 0x20 != 0 && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 & 0x1000 == 0 {
            if action == 1 && self.is_pressed() { receiver.set_pressed(false)?; }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x20000;
            return Ok(clickable);
        }
        // mTouchDelegate is constructor-null; no Native setTouchDelegate
        // producer is admitted yet. Do not substitute another listener here.
        if !clickable && flags & 0x40000000 == 0 { return Ok(false); }
        match action {
            1 => {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x20000;
                if flags & super::tooltip::TOOLTIP != 0 { unsafe { self.tooltip_up()? }; }
                if !clickable {
                    self.remove_tap_callback()?; self.remove_long_press_callback()?;
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.in_context_button_press = false; fields.has_performed_long_press = false; fields.ignore_next_up_event = false;
                } else {
                    let prepressed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x02000000 != 0;
                    if self.is_pressed() || prepressed {
                        let focus_taken = if self.is_focusable() && self.is_focusable_in_touch_mode() && !self.is_focused() {
                            receiver.request_focus(130, None)?
                        } else { false };
                        if prepressed { self.set_pressed_at(receiver, true, x, y)?; }
                        let click = {
                            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            !fields.has_performed_long_press && !fields.ignore_next_up_event
                        };
                        if click {
                            self.remove_long_press_callback()?;
                            if !focus_taken {
                                let action = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).perform_click
                                    .get_or_insert_with(|| TouchAction::new(self, ActionKind::Click)).clone();
                                if !self.reference()?.post_queued_action(action, 0)? { self.perform_click_internal(receiver)?; }
                            }
                        }
                        let unset = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unset_pressed_state
                            .get_or_insert_with(|| TouchAction::new(self, ActionKind::UnsetPressed)).clone();
                        if prepressed {
                            self.reference()?.post_queued_action(unset, i64::from(ViewConfiguration::pressed_state_duration()))?;
                        } else if !self.reference()?.post_queued_action(unset.clone(), 0)? { unset.run()?; }
                        self.remove_tap_callback()?;
                    }
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_next_up_event = false;
                }
            },
            0 => {
                if event.source() == 0x1002 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 |= 0x20000; }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_performed_long_press = false;
                if !clickable { self.check_for_long_click(i64::from(ViewConfiguration::long_press_timeout()?), x, y, 3)?; }
                else {
                    if unsafe { self.perform_button_action_on_touch_down(event, [x, y])? } {
                        return Ok(true);
                    }
                    if self.is_in_scrolling_container()? {
                        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x02000000;
                        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_check_for_tap
                            .get_or_insert_with(|| TouchAction::new(self, ActionKind::Tap(Mutex::new([0.0; 2])))).clone();
                        let point = event.point(0)?;
                        if let ActionKind::Tap(anchor) = &pending.kind {
                            *anchor.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = [point.x, point.y];
                        }
                        self.reference()?.post_queued_action(pending, i64::from(ViewConfiguration::tap_timeout()))?;
                    } else {
                        self.set_pressed_at(receiver, true, x, y)?;
                        self.check_for_long_click(i64::from(ViewConfiguration::long_press_timeout()?), x, y, 3)?;
                    }
                }
            },
            3 => {
                if clickable { receiver.set_pressed(false)?; }
                self.remove_tap_callback()?; self.remove_long_press_callback()?;
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.in_context_button_press = false; fields.has_performed_long_press = false;
                fields.ignore_next_up_event = false; fields.private_flags3 &= !0x20000;
            },
            2 => {
                if clickable { receiver.drawable_hotspot_changed(x, y)?; }
                let classification = event.classification();
                let mut slop = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touch_slop;
                if classification == 1 && self.has_pending_long_press_callback() {
                    if !self.point_in_view(x, y, slop as f32) {
                        self.remove_long_press_callback()?;
                        let timeout = ViewConfiguration::long_press_timeout()?;
                        let multiplier = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ambiguous_gesture_multiplier;
                        let delay = ((timeout as f32 * multiplier) as i64)
                            .wrapping_sub(event.event_time().wrapping_sub(event.down_time()));
                        self.check_for_long_click(delay, x, y, 3)?;
                    }
                    let multiplier = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ambiguous_gesture_multiplier;
                    slop = (slop as f32 * multiplier) as i32;
                }
                if !self.point_in_view(x, y, slop as f32) {
                    self.remove_tap_callback()?; self.remove_long_press_callback()?;
                    if self.is_pressed() { receiver.set_pressed(false)?; }
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x20000;
                }
                if classification == 2 && self.has_pending_long_press_callback() {
                    self.remove_long_press_callback()?;
                    self.check_for_long_click(0, x, y, 4)?;
                }
            },
            _ => {},
        }
        Ok(true)
    }
}

impl View {
    /// Original View.cancelLongPress removes long-press before tap, including its prepressed flag.
    pub fn cancel_long_press_super(&self)->Result<(),CallbackFailure>{
        self.remove_long_press_callback()?;self.remove_tap_callback()
    }
}
