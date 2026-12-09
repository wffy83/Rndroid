// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/DropDownListView.java
//   Copyright (C) 2015 The Android Open Source Project

//! AutoScrollHelper.AbsListViewAutoScroller used by DropDownListView.
use super::{ListView, Result, ViewObject};
use crate::{
    native_animation_utils::current_animation_time_millis,
    native_choreographer::RunnableCallback,
    native_input_event::InputEvent,
    native_motion_event::MotionEvent,
    native_view::{QueuedActionRoot, QueuedViewAction, ViewReadLoan},
    native_view_configuration::ViewConfiguration,
};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Mutex, PoisonError, Weak};

const RAMP_MILLIS: i64 = 500;

#[derive(Default)]
struct Scroller {
    animating: bool,
    needs_reset: bool,
    needs_cancel: bool,
    already_delayed: bool,
    velocity: f32,
    start: i64,
    previous_frame: i64,
    stop: Option<(i64, i64, f32)>,
}

impl Scroller {
    fn value_at(&self, now: i64) -> f32 {
        if now < self.start {
            return 0.0;
        }
        if let Some((stop_time, ramp, stop_value)) = self.stop.filter(|stop| now >= stop.0) {
            (1.0 - stop_value)
                + stop_value * ((now - stop_time) as f32 / ramp as f32).clamp(0.0, 1.0)
        } else {
            0.5 * ((now - self.start) as f32 / RAMP_MILLIS as f32).clamp(0.0, 1.0)
        }
    }

    fn request_stop(&mut self, now: i64) {
        if self.needs_reset {
            self.animating = false;
        } else {
            self.stop = Some((
                now,
                (now - self.start).clamp(0, RAMP_MILLIS),
                self.value_at(now),
            ));
        }
    }
}

pub(super) struct AutoScroller {
    // AutoScroller / weak self reference / obtain an owned queued action / final scroller release.
    same: Weak<Self>,
    // ListView / weak target / scroll and capture the caller while queued / list detach cancels it.
    list: Weak<ListView>,
    token: CallbackToken,
    // Choreographer callback / owned, weak back-reference / advance the frame / list detach removes it.
    frame: RunnableCallback,
    velocities: [f32; 2],
    state: Mutex<Scroller>,
}

impl AutoScroller {
    fn new(list: Weak<ListView>) -> Result<Arc<Self>> {
        let density = crate::native_system_resources::density_for_resources(
            &native_system_resources_client::Resources::system(),
        ).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let speed = |dp| ((dp * density + 0.5_f32) as i32) as f32 / 1000.0;
        Ok(Arc::new_cyclic(|same: &Weak<Self>| {
            let weak = same.clone();
            Self {
                same: same.clone(),
                list,
                token: CallbackToken::new(),
                frame: RunnableCallback::new(move || {
                    if let Some(scroller) = weak.upgrade() {
                        unsafe { scroller.run()? };
                    }
                    Ok(())
                }),
                velocities: [speed(315.0_f32), speed(1575.0_f32)],
                state: Mutex::new(Scroller::default()),
            }
        }))
    }

    fn edge_velocity(&self, y: f32, height: f32, animating: bool) -> f32 {
        let edge = height * 0.2;
        if edge <= 0.0 {
            return 0.0;
        }
        let edge_value = |distance: f32| {
            if distance >= edge {
                0.0
            } else if distance >= 0.0 {
                1.0 - distance / edge
            } else if animating {
                1.0
            } else {
                0.0
            }
        };
        let relative = edge_value(height - y) - edge_value(y);
        if relative == 0.0 {
            return 0.0;
        }
        (relative * relative * height * 0.001)
            .clamp(self.velocities[0], self.velocities[1])
            .copysign(relative)
    }

    unsafe fn on_touch(self: &Arc<Self>, list: &ListView, event: &MotionEvent) -> Result<()> {
        match event.action_masked() {
            0 | 2 => {
                let point = event.point(0)?;
                let (velocity, animating) = {
                    let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                    if event.action_masked() == 0 {
                        state.needs_cancel = true;
                        state.already_delayed = false;
                    }
                    state.velocity = self.edge_velocity(
                        point.y,
                        list.inherited_view().height() as f32,
                        state.animating,
                    );
                    (state.velocity, state.animating)
                };
                if !animating && list.can_dropdown_auto_scroll(velocity)? {
                    let delayed = {
                        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                        state.animating = true;
                        state.needs_reset = true;
                        let delayed = !state.already_delayed;
                        state.already_delayed = true;
                        delayed
                    };
                    if delayed {
                        let target = list.inherited_view().reference()?;
                        unsafe {
                            target.post_queued_on_animation_delayed(
                                self.clone(),
                                i64::from(ViewConfiguration::tap_timeout()),
                            )?
                        };
                    } else {
                        unsafe { self.run()? };
                    }
                }
            }
            1 | 3 => self.request_stop(),
            _ => {}
        }
        Ok(())
    }

    fn request_stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.animating {
            state.request_stop(current_animation_time_millis());
        }
    }

    fn is_registered(&self, list: &ListView) -> bool {
        list.inherited_view().is_attached_to_window()
            && list.state().dropdown_scroller.as_ref()
                .is_some_and(|registered| std::ptr::eq(registered.as_ref(), self))
    }
}

impl QueuedViewAction for AutoScroller {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let Some(list) = self.list.upgrade() else {
            return Ok(None);
        };
        let source = list.inherited_view().reference()?;
        Ok(self
            .same
            .upgrade()
            .map(|action| QueuedActionRoot::with_callback_source(action, source.callback_source())))
    }
    fn choreographer_callback(&self) -> Option<&RunnableCallback> {
        Some(&self.frame)
    }

    unsafe fn run(&self) -> Result<()> {
        let (Some(list), Some(action)) = (self.list.upgrade(), self.same.upgrade()) else {
            return Ok(());
        };
        if !self.is_registered(&list) {
            return Ok(());
        }
        let now = current_animation_time_millis();
        let velocity = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if !state.animating {
                return Ok(());
            }
            if state.needs_reset {
                state.needs_reset = false;
                state.start = now;
                state.previous_frame = now;
                state.stop = None;
            }
            if state
                .stop
                .is_some_and(|(stop, ramp, _)| stop > 0 && now > stop + ramp)
            {
                state.animating = false;
                return Ok(());
            }
            state.velocity
        };
        if !list.can_dropdown_auto_scroll(velocity)? {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .animating = false;
            return Ok(());
        }
        let cancel = std::mem::take(
            &mut self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .needs_cancel,
        );
        if cancel {
            let time = crate::native_system_clock_client::uptime_millis();
            let event = MotionEvent::obtain_single(time, time, 3, 0.0, 0.0, 0);
            let cancelled = unsafe { list.on_touch_event(&event) };
            cancelled.and(event.recycle())?;
            if !self.is_registered(&list) { return Ok(()); }
        }
        let delta = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let time = current_animation_time_millis();
            let value = state.value_at(time);
            let elapsed = time - std::mem::replace(&mut state.previous_frame, time);
            (elapsed as f32 * (-4.0 * value * value + 4.0 * value) * state.velocity) as i32
        };
        unsafe { list.scroll_list_by(delta)? };
        // Scrolling can close the popup in a listener. Its detached View must
        // never receive a replacement frame after detach removed this action.
        if self.is_registered(&list) {
            unsafe { list.inherited_view()
                .reference()?
                .post_queued_on_animation(action)? };
        }
        Ok(())
    }
}

impl ListView {
    pub(super) fn cancel_dropdown_scroll_on_detach(&self, source: &ViewReadLoan<'_>) -> Result<()> {
        let scroller = self.state().dropdown_scroller.take();
        if let Some(scroller) = scroller {
            scroller
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .animating = false;
            source.remove_queued_action(scroller.as_ref())?;
        }
        Ok(())
    }

    pub(super) unsafe fn update_forwarded_auto_scroll(
        &self,
        event: &MotionEvent,
        handled: bool,
    ) -> Result<()> {
        let scroller = self.state().dropdown_scroller.clone();
        if !handled || !self.inherited_view().is_attached_to_window() {
            if let Some(scroller) = scroller {
                scroller.request_stop();
            }
            return Ok(());
        }
        let scroller = if let Some(scroller) = scroller {
            scroller
        } else {
            let scroller = AutoScroller::new(self.same.clone())?;
            self.state().dropdown_scroller = Some(scroller.clone());
            scroller
        };
        unsafe { scroller.on_touch(self, event) }
    }

    fn can_dropdown_auto_scroll(&self, velocity: f32) -> Result<bool> {
        let (items, children) = self.dropdown_row_counts();
        if items == 0 || velocity == 0.0 || velocity.is_nan() {
            return Ok(false);
        }
        let first = self.base.first_visible_position();
        if velocity > 0.0 && first.wrapping_add(children) >= items {
            let last = self
                .child(children.wrapping_sub(1))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(last.view().bounds()[3] > self.inherited_view().height());
        }
        if velocity < 0.0 && first <= 0 {
            let first = self
                .child(0)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(first.view().bounds()[1] < 0);
        }
        Ok(true)
    }
}
