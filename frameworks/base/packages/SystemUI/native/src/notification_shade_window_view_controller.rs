// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/shade/NotificationShadeWindowViewController.java
// Copyright (C) 2019 The Android Open Source Project

//! NotificationShadeWindowViewController's routing for the real status bar, Shade and Keyguard.
use crate::{
    notification_shade_window_view::InteractionEventHandler,
    status_bar_state_controller::StatusBarStateController,
};
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::{BorrowedMotionEvent, MotionEvent};
use native_view_client::View;
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc};

const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_CANCEL: i32 = 3;
const ACTION_POINTER_DOWN: i32 = 5;

/// The original controllers supplying the touched panel and status bar. These
/// methods operate on their current views/state on MAIN.
pub(crate) trait TouchEffects {
    fn has_status_bar_view(&self) -> bool;
    fn status_bar_window_is_showing(&self) -> bool;
    fn touch_is_within_status_bar(&self, x: f32, y: f32) -> Result<bool, CallbackFailure>;
    fn send_touch_to_status_bar(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn should_ignore_touch(&self) -> bool;
    fn is_playing_canned_unlock_animation(&self) -> bool;
    fn is_occlusion_transition_running(&self) -> bool;
    fn collect_touch(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn collect_motion_event_complete(&self) -> Result<(), CallbackFailure>;
    fn handle_pulsing_wakeup_gesture(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn keyguard_dispatch_touch_event(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn is_brightness_mirror_visible(&self) -> bool;
    fn close_controls_if_outside_touch(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn extend_doze_pulse(&self) -> Result<(), CallbackFailure>;
    fn lock_icon_touch(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn is_panel_fully_collapsed(&self) -> bool;
    fn is_panel_fully_expanded(&self) -> bool;
    fn is_pulsing(&self) -> bool;
    fn is_docked(&self) -> bool;
    fn keyguard_should_intercept_touch(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn lock_icon_intercept_touch(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn is_bouncer_showing(&self) -> bool;
    fn drag_down_enabled(&self) -> bool;
    fn is_dragging_down(&self) -> bool;
    fn drag_down_intercept(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn drag_down_touch(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn stop_stack_scroll_intercept(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn handle_external_panel_intercept(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure>;
    fn keyguard_on_touch(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn set_status_bar_interacting(&self, interacting: bool) -> Result<(), CallbackFailure>;
    fn obtain_touch_cancellation(&self, down: Option<&MotionEvent>) -> Result<MotionEvent, CallbackFailure>;
    fn set_ambient_swiping_up(&self, swiping: bool);
    fn intercept_media_key(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure>;
    fn dispatch_key_event_pre_ime(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure>;
    fn on_back_pressed(&self) -> Result<(), CallbackFailure>;
    fn on_menu_pressed(&self) -> Result<bool, CallbackFailure>;
    fn on_space_pressed(&self) -> Result<bool, CallbackFailure>;
    fn send_media_volume_key(&self, event: &BorrowedKeyEvent) -> Result<(), CallbackFailure>;
}

pub(crate) trait MultiShadeMotion {
    fn should_intercept(&self, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure>;
    fn on_touch(&self, event: &BorrowedMotionEvent, width: i32) -> Result<bool, CallbackFailure>;
}

pub(crate) struct NotificationShadeWindowViewController {
    status_bar: Arc<StatusBarStateController>,
    effects: Rc<dyn TouchEffects>,
    multi_shade: Option<Rc<dyn MultiShadeMotion>>,
    touch_active: Cell<bool>,
    touch_cancelled: Cell<bool>,
    down: RefCell<Option<MotionEvent>>,
    expand_animation_running: Cell<bool>,
    expanding_below_notch: Cell<bool>,
    tracking_bar_gesture: Cell<bool>,
}

impl NotificationShadeWindowViewController {
    pub(crate) fn new(status_bar: Arc<StatusBarStateController>, effects: Rc<dyn TouchEffects>,
        multi_shade: Option<Rc<dyn MultiShadeMotion>>) -> Rc<Self> {
        Rc::new(Self {
            status_bar, effects, multi_shade,
            touch_active: Cell::new(false), touch_cancelled: Cell::new(false), down: RefCell::new(None),
            expand_animation_running: Cell::new(false), expanding_below_notch: Cell::new(false),
            tracking_bar_gesture: Cell::new(false),
        })
    }

    pub(crate) fn set_expand_animation_running(&self, running: bool) {
        self.expand_animation_running.set(running);
    }

    pub(crate) fn cancel_current_touch(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.touch_active.get() {
            let event = self.effects.obtain_touch_cancellation(self.down.borrow().as_ref())?;
            let sent = view.dispatch_touch_event(event.borrowed());
            let recycled = event.recycle();
            sent.map(|_| ()).and(recycled)?;
            self.touch_cancelled.set(true);
        }
        self.effects.set_ambient_swiping_up(false);
        Ok(())
    }

    pub(crate) fn retire(&self) -> Result<(), CallbackFailure> {
        self.touch_active.set(false);
        self.touch_cancelled.set(false);
        self.expanding_below_notch.set(false);
        let old = self.down.borrow_mut().take();
        let retired = old.map_or(Ok(()), MotionEvent::recycle);
        let interaction = if self.tracking_bar_gesture.replace(false) {
            self.effects.set_status_bar_interacting(false)
        } else {
            Ok(())
        };
        retired.and(interaction)
    }

    fn track_gesture(&self, action: i32, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure> {
        match action {
            ACTION_DOWN => {
                let down = event.copy()?;
                let old = self.down.replace(Some(down));
                old.map_or(Ok(()), MotionEvent::recycle)?;
                self.touch_active.set(true);
                self.touch_cancelled.set(false);
            }
            ACTION_UP | ACTION_CANCEL => {
                self.touch_active.set(false);
                let old = self.down.take();
                old.map_or(Ok(()), MotionEvent::recycle)?;
            }
            _ => (),
        }
        Ok(())
    }
}

impl InteractionEventHandler for NotificationShadeWindowViewController {
    fn retire(&self) -> Result<(), CallbackFailure> {
        NotificationShadeWindowViewController::retire(self)
    }
    fn handle_dispatch_touch_event(&self, view: &View, event: &BorrowedMotionEvent)
        -> Result<Option<bool>, CallbackFailure> {
        if !self.effects.has_status_bar_view() {
            native_log_output::warning_record(native_log_output::MAIN, "NotificationShadeWindowViewController",
                "Ignoring touch while statusBarView not yet set.");
            return Ok(Some(false));
        }

        let action = event.action_masked()?;
        let ending = matches!(action, ACTION_UP | ACTION_CANCEL);
        let mut below_notch = self.expanding_below_notch.get();
        if ending {
            self.expanding_below_notch.set(false);
        }
        if action != ACTION_CANCEL && self.effects.should_ignore_touch() {
            return Ok(Some(false));
        }

        self.track_gesture(action, event)?;
        if self.touch_cancelled.get() || self.expand_animation_running.get() {
            return Ok(Some(false));
        }
        if self.effects.is_playing_canned_unlock_animation() {
            // ACTION_CANCEL may enter the same dispatcher. It delivers the terminal
            // event once and clears ownership before any new dispatch can start.
            self.cancel_current_touch(view)?;
            return Ok(Some(true));
        }
        if self.effects.is_occlusion_transition_running() {
            return Ok(Some(false));
        }

        self.effects.collect_touch(event)?;
        self.effects.handle_pulsing_wakeup_gesture(event)?;
        if self.effects.keyguard_dispatch_touch_event(event)? {
            return Ok(Some(true));
        }
        if self.effects.is_brightness_mirror_visible() && action == ACTION_POINTER_DOWN {
            return Ok(Some(false));
        }
        if action == ACTION_DOWN {
            self.effects.close_controls_if_outside_touch(event)?;
        }
        if self.status_bar.is_dozing() {
            self.effects.extend_doze_pulse()?;
        }
        self.effects.lock_icon_touch(event)?;

        let bottom = view.bounds()?[3];
        if action == ACTION_DOWN && event.y(0)? >= bottom as f32 {
            below_notch = true;
            self.expanding_below_notch.set(true);
        }
        if below_notch {
            return self.effects.send_touch_to_status_bar(event).map(Some);
        }

        if self.tracking_bar_gesture.get() {
            let sent = self.effects.send_touch_to_status_bar(event)?;
            if ending {
                self.tracking_bar_gesture.set(false);
            }
            return Ok(Some(sent));
        }
        if action == ACTION_DOWN && self.effects.is_panel_fully_collapsed()
            && self.effects.touch_is_within_status_bar(event.raw_x()?, event.raw_y()?)? {
            if self.effects.status_bar_window_is_showing() {
                self.tracking_bar_gesture.set(true);
                return self.effects.send_touch_to_status_bar(event).map(Some);
            }
            return Ok(Some(true));
        }
        Ok(None)
    }

    fn dispatch_touch_event_complete(&self) -> Result<(), CallbackFailure> {
        self.effects.collect_motion_event_complete()
    }

    fn should_intercept_touch_event(&self, event: &BorrowedMotionEvent)
        -> Result<bool, CallbackFailure> {
        if self.status_bar.is_dozing() && !self.effects.is_pulsing() && !self.effects.is_docked() {
            return Ok(true);
        }
        if self.effects.keyguard_should_intercept_touch(event)? || self.effects.lock_icon_intercept_touch(event)? {
            return Ok(true);
        }
        if let Some(multi_shade) = &self.multi_shade {
            return multi_shade.should_intercept(event);
        }
        if self.effects.is_panel_fully_expanded() && self.effects.drag_down_enabled()
            && !self.effects.is_bouncer_showing() && !self.status_bar.is_dozing() {
            return self.effects.drag_down_intercept(event);
        }
        Ok(false)
    }

    fn did_intercept(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure> {
        let cancellation = event.copy()?;
        let result = (|| {
            let borrowed = cancellation.borrowed();
            borrowed.set_action(ACTION_CANCEL)?;
            self.effects.stop_stack_scroll_intercept(&borrowed)?;
            self.effects.handle_external_panel_intercept(&borrowed)
        })();
        result.and(cancellation.recycle())
    }

    fn handle_touch_event(&self, view: &View, event: &BorrowedMotionEvent) -> Result<bool, CallbackFailure> {
        let handled = self.status_bar.is_dozing() && !self.effects.is_pulsing();
        if self.effects.keyguard_on_touch(event)? {
            return Ok(true);
        }
        if let Some(multi_shade) = &self.multi_shade {
            let [left, _, right, _] = view.bounds()?;
            return multi_shade.on_touch(event, right - left);
        }
        if self.effects.drag_down_enabled() || self.effects.is_dragging_down() {
            return Ok(self.effects.drag_down_touch(event)? || handled);
        }
        Ok(handled)
    }

    fn did_not_handle_touch_event(&self, event: &BorrowedMotionEvent) -> Result<(), CallbackFailure> {
        if matches!(event.action_masked()?, ACTION_UP | ACTION_CANCEL) {
            self.effects.set_status_bar_interacting(false)?;
        }
        Ok(())
    }
    fn intercept_media_key(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure> {
        self.effects.intercept_media_key(event)
    }

    fn dispatch_key_event_pre_ime(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure> {
        self.effects.dispatch_key_event_pre_ime(event)
    }

    fn dispatch_key_event(&self, event: &BorrowedKeyEvent) -> Result<bool, CallbackFailure> {
        const KEYCODE_BACK: i32 = 4;
        const KEYCODE_VOLUME_UP: i32 = 24;
        const KEYCODE_VOLUME_DOWN: i32 = 25;
        const KEYCODE_SPACE: i32 = 62;
        const KEYCODE_MENU: i32 = 82;
        let (action, code) = event.action_and_code()?;
        let down = action == ACTION_DOWN;
        match code {
            KEYCODE_BACK => {
                if !down {
                    self.effects.on_back_pressed()?;
                }
                Ok(true)
            }
            KEYCODE_MENU if !down => self.effects.on_menu_pressed(),
            KEYCODE_SPACE if !down => self.effects.on_space_pressed(),
            KEYCODE_VOLUME_DOWN | KEYCODE_VOLUME_UP if self.status_bar.is_dozing() => {
                self.effects.send_media_volume_key(event)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

}
