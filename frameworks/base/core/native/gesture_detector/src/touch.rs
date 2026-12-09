// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GestureDetector event stream. Storage loans never span a listener,
//! Handler operation or final release. Callback reentry observes the live fields.
use super::*;
use native_application_abi::SourceLease;
use crate::native_input_event::InputEvent;
use crate::native_velocity_tracker::VelocityTracker;

impl GestureDetector {
    fn state<R>(&self, operation: impl FnOnce(&mut Fields) -> R) -> R {
        operation(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    fn gesture_listener(&self) -> Result<Arc<dyn OnGestureListener>, CallbackFailure> {
        self.listener.get().expect("original final listener assigned").clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn double_listener(&self) -> Result<Arc<dyn OnDoubleTapListener>, CallbackFailure> {
        self.state(|f| f.double_tap_listener.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn tracker(&self) -> Result<Arc<VelocityTracker>, CallbackFailure> {
        self.state(|f| f.velocity_tracker.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn handler(&self) -> &Handler { self.handler.get().expect("original GestureHandler assigned") }
    /// Same Handler identity. Only the accepted message owns this detector and
    /// actual enclosing source; the resident Handler keeps its weak receiver.
    unsafe fn post(self: &Arc<Self>, source: &SourceLease, what: i32, classification: i32,
        when: i64, delayed: bool) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(what); message.set_arg1(classification);
        let keep = SourceLease::Rust(Arc::new((source.clone(), self.clone())));
        let handler = crate::native_handler_runtime_owner::handler_with_source_lease(
            self.handler().clone().into_owned_native_handle(), keep);
        let result = if delayed {
            crate::native_message::send_to_handler_delayed(message.as_raw(), handler, when)
        } else {
            crate::native_message::send_to_handler_at_time(message.as_raw(), handler, when as u64)
        };
        result.map(|_accepted| ()).map_err(|error| CallbackFailure::from_owned_handle(error))
    }
    /// Original event entry on its GestureHandler owner.
    ///
    /// # Safety
    /// The caller must supply the actual enclosing source and follow the
    /// original event-thread contract. The selected event and enclosing
    /// component/code must remain valid through callbacks and their RETURN;
    /// accepted delayed messages retain the same source.
    pub unsafe fn on_touch_event(self: &Arc<Self>, event: Option<Arc<MotionEvent>>, source: SourceLease)
        -> Result<bool, CallbackFailure> {
        if self.verifier.get().expect("original verifier assigned").is_some() {
            return Err(unpaired("eng GestureDetector consistency verification is not implemented"));
        }
        let ev = event.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let action = ev.action();
        if let Some(old) = self.state(|f| f.current_motion_event.clone()) { old.recycle()?; }
        let current = ev.copy_event();
        let retired = self.state(|f| f.current_motion_event.replace(current));
        drop(retired);
        if self.state(|f| f.velocity_tracker.is_none()) {
            let tracker = VelocityTracker::obtain()?;
            let retired = self.state(|f| f.velocity_tracker.replace(tracker)); drop(retired);
        }
        self.tracker()?.add_movement(Some(ev))?;
        let pointer_up = action & 0xff == 6;
        let skip = if pointer_up { ev.action_index() } else { -1 };
        let generated = ev.flags() & 8 != 0; // FLAG_IS_GENERATED_GESTURE
        let count = ev.pointer_count();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for index in 0..count {
            if index == skip { continue; }
            let point = ev.point(index)?; x += point.x; y += point.y;
        }
        let divisor = if pointer_up { count - 1 } else { count } as f32;
        let (focus_x, focus_y) = (x / divisor, y / divisor);
        let mut handled = false;
        match action & 0xff {
            5 => {
                self.focus(focus_x, focus_y);
                self.cancel_taps();
            },
            6 => {
                self.focus(focus_x, focus_y);
                self.tracker()?.compute_current_velocity(1000, self.state(|f| f.maximum_fling_velocity) as f32);
                let up = ev.action_index();
                let id = ev.point(up)?.id;
                let x = self.tracker()?.axis_velocity(0, id);
                let y = self.tracker()?.axis_velocity(1, id);
                for index in 0..count {
                    if index == up { continue; }
                    let id = ev.point(index)?.id;
                    let dot = x * self.tracker()?.axis_velocity(0, id)
                        + y * self.tracker()?.axis_velocity(1, id);
                    if dot < 0.0 { self.tracker()?.clear(); break; }
                }
            },
            0 => {
                if self.state(|f| f.double_tap_listener.is_some()) {
                    let had_tap = self.handler().has_messages(3, None);
                    if had_tap { self.handler().remove_messages(3); }
                    let (down, up) = self.state(|f| (f.current_down_event.clone(), f.previous_up_event.clone()));
                    let double = match (&down, &up) {
                        (Some(down), Some(up)) if had_tap => self.considered_double_tap(down, up, ev)?,
                        _ => false,
                    };
                    if double {
                        self.state(|f| f.is_double_tapping = true);
                        self.record_gesture_classification(2)?;
                        handled |= callback((self.double_listener()?, self.state(|f| f.current_down_event.clone())),
                            |(listener, down)| listener.on_double_tap(down.as_deref()))?;
                        // Re-read after onDoubleTap; a callback can replace this field.
                        handled |= callback((self.double_listener()?, ev.clone()),
                            |(listener, event)| listener.on_double_tap_event(Some(event)))?;
                    } else { self.post(&source, 3, 0, i64::from(timeouts()?.double_tap), true)?; }
                }
                self.focus(focus_x, focus_y);
                if let Some(old) = self.state(|f| f.current_down_event.clone()) { old.recycle()?; }
                let current = ev.copy_event();
                let retired = self.state(|f| f.current_down_event.replace(current)); drop(retired);
                self.state(|f| {
                    f.always_in_tap_region = true; f.always_in_bigger_tap_region = true;
                    f.still_down = true; f.in_long_press = false;
                    f.defer_confirm_single_tap = false; f.has_recorded_classification = false;
                });
                if self.state(|f| f.is_longpress_enabled) {
                    self.handler().remove_messages(2);
                    let down = self.state(|f| f.current_down_event.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let when = down.down_time().wrapping_add(i64::from(ViewConfiguration::long_press_timeout()?));
                    self.post(&source, 2, 3, when, false)?;
                }
                let down = self.state(|f| f.current_down_event.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.post(&source, 1, 0, down.down_time().wrapping_add(i64::from(timeouts()?.tap)), false)?;
                handled |= callback((self.gesture_listener()?, ev.clone()), |(listener, event)| listener.on_down(Some(event)))?;
            },
            2 => {
                if !self.state(|f| f.in_long_press || f.in_context_click) {
                    let classification = ev.classification();
                    let pending_long = self.handler().has_messages(2, None);
                    let (scroll_x, scroll_y) = self.state(|f| (f.last_focus_x - focus_x, f.last_focus_y - focus_y));
                    if self.state(|f| f.is_double_tapping) {
                        self.record_gesture_classification(2)?;
                        handled |= callback((self.double_listener()?, ev.clone()),
                            |(listener, event)| listener.on_double_tap_event(Some(event)))?;
                    } else if self.state(|f| f.always_in_tap_region) {
                        let (dx, dy) = self.state(|f| ((focus_x - f.down_focus_x) as i32, (focus_y - f.down_focus_y) as i32));
                        let distance = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
                        let mut slop = if generated { 0 } else { self.state(|f| f.touch_slop_square) };
                        if pending_long && classification == 1 {
                            if distance > slop {
                                self.handler().remove_messages(2);
                                let timeout = ViewConfiguration::long_press_timeout()? as f32;
                                let delay = (timeout * self.state(|f| f.ambiguous_gesture_multiplier)) as i64;
                                self.post(&source, 2, 3, ev.down_time().wrapping_add(delay), false)?;
                            }
                            let factor = self.state(|f| f.ambiguous_gesture_multiplier);
                            slop = (slop as f32 * (factor * factor)) as i32;
                        }
                        if distance > slop {
                            self.record_gesture_classification(5)?;
                            handled = self.scroll(ev, scroll_x, scroll_y)?;
                            self.state(|f| { f.last_focus_x = focus_x; f.last_focus_y = focus_y; f.always_in_tap_region = false; });
                            self.handler().remove_messages(3); self.handler().remove_messages(1); self.handler().remove_messages(2);
                        }
                        let double_slop = if generated { 0 } else { self.state(|f| f.double_tap_touch_slop_square) };
                        if distance > double_slop { self.state(|f| f.always_in_bigger_tap_region = false); }
                    } else if scroll_x.abs() >= 1.0 || scroll_y.abs() >= 1.0 {
                        self.record_gesture_classification(5)?;
                        handled = self.scroll(ev, scroll_x, scroll_y)?;
                        self.state(|f| { f.last_focus_x = focus_x; f.last_focus_y = focus_y; });
                    }
                    if classification == 2 && pending_long {
                        self.handler().remove_messages(2);
                        self.post(&source, 2, 4, 0, true)?;
                    }
                }
            },
            1 => {
                self.state(|f| f.still_down = false);
                let current_up = ev.copy_event();
                if self.state(|f| f.is_double_tapping) {
                    self.record_gesture_classification(2)?;
                    handled |= callback((self.double_listener()?, ev.clone()), |(listener, event)| listener.on_double_tap_event(Some(event)))?;
                } else if self.state(|f| f.in_long_press) {
                    self.handler().remove_messages(3); self.state(|f| f.in_long_press = false);
                } else if self.state(|f| f.always_in_tap_region && !f.ignore_next_up_event) {
                    self.record_gesture_classification(1)?;
                    handled = callback((self.gesture_listener()?, ev.clone()), |(listener, event)| listener.on_single_tap_up(Some(event)))?;
                    if self.state(|f| f.defer_confirm_single_tap && f.double_tap_listener.is_some()) {
                        let _ = callback((self.double_listener()?, ev.clone()), |(listener, event)| listener.on_single_tap_confirmed(Some(event)))?;
                    }
                } else if !self.state(|f| f.ignore_next_up_event) {
                    let tracker = self.tracker()?;
                    let id = ev.point(0)?.id;
                    tracker.compute_current_velocity(1000, self.state(|f| f.maximum_fling_velocity) as f32);
                    let y = tracker.axis_velocity(1, id); let x = tracker.axis_velocity(0, id);
                    if y.abs() > self.state(|f| f.minimum_fling_velocity) as f32
                        || x.abs() > self.state(|f| f.minimum_fling_velocity) as f32 {
                        handled = callback((self.gesture_listener()?, self.state(|f| f.current_down_event.clone()), ev.clone()),
                            |(listener, down, event)| listener.on_fling(down.as_deref(), Some(event), x, y))?;
                    }
                }
                if let Some(old) = self.state(|f| f.previous_up_event.clone()) { old.recycle()?; }
                let retired = self.state(|f| f.previous_up_event.replace(current_up)); drop(retired);
                if let Some(tracker) = self.state(|f| f.velocity_tracker.clone()) {
                    tracker.recycle()?;
                    let retired = self.state(|f| f.velocity_tracker.take()); drop(retired);
                }
                self.state(|f| { f.is_double_tapping = false; f.defer_confirm_single_tap = false; f.ignore_next_up_event = false; });
                self.handler().remove_messages(1); self.handler().remove_messages(2);
            },
            3 => self.cancel()?,
            _ => {},
        }
        Ok(handled)
    }
    unsafe fn scroll(&self, event: &Arc<MotionEvent>, x: f32, y: f32) -> Result<bool, CallbackFailure> {
        callback((self.gesture_listener()?, self.state(|f| f.current_down_event.clone()), event.clone()),
            |(listener, down, event)| listener.on_scroll(down.as_deref(), Some(event), x, y))
    }
    fn focus(&self, x: f32, y: f32) {
        self.state(|f| { f.down_focus_x = x; f.last_focus_x = x; f.down_focus_y = y; f.last_focus_y = y; });
    }
    fn cancel(&self) -> Result<(), CallbackFailure> {
        self.handler().remove_messages(1); self.handler().remove_messages(2); self.handler().remove_messages(3);
        self.tracker()?.recycle()?;
        let retired = self.state(|f| f.velocity_tracker.take()); drop(retired);
        self.state(|f| {
            f.is_double_tapping = false; f.still_down = false; f.always_in_tap_region = false;
            f.always_in_bigger_tap_region = false; f.defer_confirm_single_tap = false;
            f.in_long_press = false; f.in_context_click = false; f.ignore_next_up_event = false;
        });
        Ok(())
    }
    fn cancel_taps(&self) {
        self.handler().remove_messages(1); self.handler().remove_messages(2); self.handler().remove_messages(3);
        self.state(|f| {
            f.is_double_tapping = false; f.always_in_tap_region = false; f.always_in_bigger_tap_region = false;
            f.defer_confirm_single_tap = false; f.in_long_press = false; f.in_context_click = false; f.ignore_next_up_event = false;
        });
    }
    fn considered_double_tap(&self, first: &MotionEvent, up: &MotionEvent, second: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        if !self.state(|f| f.always_in_bigger_tap_region) { return Ok(false); }
        let delta = second.event_time().wrapping_sub(up.event_time());
        if delta > i64::from(timeouts()?.double_tap) || delta < i64::from(timeouts()?.double_tap_min) { return Ok(false); }
        let a = first.point(0)?; let b = second.point(0)?;
        let x = (a.x as i32).wrapping_sub(b.x as i32); let y = (a.y as i32).wrapping_sub(b.y as i32);
        let slop = if first.flags() & 8 != 0 { 0 } else { self.state(|f| f.double_tap_slop_square) };
        Ok(x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y)) < slop)
    }
    /// Original generic button entry, sharing the same context-click/tap state.
    /// # Safety
    /// Same original input/Handler owner and actual enclosing source through callbacks/RETURN.
    pub unsafe fn on_generic_motion_event(self: &Arc<Self>, event: Option<Arc<MotionEvent>>, _source: SourceLease)
        -> Result<bool, CallbackFailure> {
        if self.verifier.get().expect("original verifier assigned").is_some() {
            return Err(unpaired("eng GestureDetector generic consistency verification is not implemented"));
        }
        let ev = event.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let button = ev.action_button();
        match ev.action_masked() {
            11 if self.state(|f| f.context_click_listener.is_some() && !f.in_context_click && !f.in_long_press)
                && matches!(button, 32 | 2) => {
                let listener = self.state(|f| f.context_click_listener.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if callback((listener, ev.clone()), |(listener, event)| listener.on_context_click(Some(event)))? {
                    self.state(|f| f.in_context_click = true);
                    self.handler().remove_messages(2); self.handler().remove_messages(3);
                    return Ok(true);
                }
            },
            12 if self.state(|f| f.in_context_click) && matches!(button, 32 | 2) => {
                self.state(|f| { f.in_context_click = false; f.ignore_next_up_event = true; });
            },
            _ => {},
        }
        Ok(false)
    }
    /// Original independent setter, with old callback retirement outside storage.
    pub fn set_on_double_tap_listener(&self, listener: Option<Arc<dyn OnDoubleTapListener>>) {
        let retired = self.state(|f| std::mem::replace(&mut f.double_tap_listener, listener)); drop(retired);
    }
    /// Original independent context-click setter.
    pub fn set_context_click_listener(&self, listener: Option<Arc<dyn OnContextClickListener>>) {
        let retired = self.state(|f| std::mem::replace(&mut f.context_click_listener, listener)); drop(retired);
    }
    /// Original setter does not cancel an already accepted LONG_PRESS message.
    pub fn set_is_longpress_enabled(&self, enabled: bool) { self.state(|f| f.is_longpress_enabled = enabled); }
    /// Original long-press state query.
    pub fn is_longpress_enabled(&self) -> bool { self.state(|f| f.is_longpress_enabled) }
}

// Keep the actual selected callback and borrowed event owners through error
// retirement. There is no subscription, support-graph traversal or cached carrier.
pub(super) unsafe fn callback<K: Send + Sync + 'static, R>(keep: K,
    invoke: impl FnOnce(&K) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
    invoke(&keep)
}
