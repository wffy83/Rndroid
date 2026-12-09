// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Display bindings for the awake, basic SystemUI windows.

use crate::{
    collapsed_status_bar_visibility::{CollapsedStatusBarInputs, VisibilityInputs},
    keyguard_state_controller::KeyguardStateController,
    keyguard_view_mediator::KeyguardViewController,
    light_bar_transitions::TransitionState,
    notification_shade_window_controller::Policy,
    notification_shade_window_view::InteractionEventHandler,
    shade_expansion_state_manager::{PanelState, ShadeExpansionStateManager},
    status_bar_keyguard_view_manager::StatusBarKeyguardViewManager,
    status_bar_content_insets_provider::ids::STATUS_BAR_VIEW,
    status_bar_state_controller::{StatusBarStateController, KEYGUARD},
    status_bar_window_controller::StatusBarWindowController,
    status_bar_window_state_controller::StatusBarWindowStateController,
};
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::{BorrowedMotionEvent, MotionEvent};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{ScopedViewResult, TouchAction, TouchDispatch, TouchListener, View, ViewMember, ViewResult};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak as LocalWeak}, sync::{Arc, Weak}};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

pub(crate) struct CollapsedBarState {
    pub keyguard: Arc<KeyguardStateController>,
    pub bar: Arc<StatusBarStateController>,
    pub expansion: Arc<ShadeExpansionStateManager>,
}

impl TransitionState for CollapsedBarState {
    fn keyguard_going_away(&self) -> bool { self.keyguard.state().going_away }
    fn doze_amount(&self) -> f32 { self.bar.doze_amount() }
    fn animate_tint_change(&self) -> bool {
        // This graph has no biometric wake-and-unlock animation.
        !self.bar.is_dozing()
    }
}

impl CollapsedStatusBarInputs for CollapsedBarState {
    fn visibility_inputs(&self) -> Result<VisibilityInputs> {
        let keyguard = self.keyguard.state();
        let locked_shade = self.bar.state() == KEYGUARD;
        Ok(VisibilityInputs {
            shade_closed: !locked_shade && self.expansion.panel_state() == PanelState::Closed,
            shade_hides_icons: locked_shade,
            keyguard_showing: keyguard.showing,
            keyguard_fading: keyguard.fading_away.then_some((keyguard.fading_delay, keyguard.fading_duration)),
            launch_transition_fading: keyguard.launch_transition_fading,
            dozing: self.bar.is_dozing(),
            in_keyguard_state: locked_shade,
            // The basic Shade has no notification stack, ongoing-call chip or dream overlay.
            heads_up_visible: false,
            hide_for_secure_camera: false,
            hide_for_dream: false,
            transitioning_to_occluded: false,
            ongoing_call: false,
            system_event_animating: false,
        })
    }

    fn notification_inner_area(&self) -> Result<Option<ViewMember>> { Ok(None) }
    fn operator_name_view(&self) -> Result<Option<ViewMember>> { Ok(None) }
    fn notify_chip_visibility_changed(&self, _: bool) -> Result { Ok(()) }
}

pub(crate) struct ShadePolicy {
    pub keyguard: Arc<KeyguardStateController>,
    pub wallpapers: native_wallpaper_manager_client::ContextWallpaperManager,
    pub debug_build: bool,
}

impl Policy for ShadePolicy {
    fn rotation_allowed(&self) -> Result<bool> { self.keyguard.rotation_allowed() }

    fn wallpaper_supports_dark_text(&self) -> Result<bool> {
        const FLAG_SYSTEM: i32 = 1;
        const FLAG_LOCK: i32 = 2;
        const SUPPORTS_DARK_TEXT: i32 = 1;
        let hints = match self.wallpapers.color_hints(FLAG_LOCK)? {
            Some(lock) => Some(lock),
            None => self.wallpapers.color_hints(FLAG_SYSTEM)?,
        };
        Ok(hints.is_some_and(|hints| hints & SUPPORTS_DARK_TEXT != 0))
    }

    fn keyguard_showing_and_not_occluded(&self) -> bool {
        let keyguard = self.keyguard.state();
        keyguard.showing && !keyguard.occluded
    }

    fn animating_keyguard_surface(&self) -> bool {
        self.keyguard.state().going_away
    }

    // These consumers belong to Doze, biometrics and notification remote input.
    // The awake basic window uses the normal focus and refresh-rate branches.
    fn always_on(&self) -> Result<bool> { Ok(false) }
    fn ignore_touches_for_screen_off(&self) -> bool { false }
    fn bypass_enabled(&self) -> bool { false }
    fn udfps_enrolled_for_current_user(&self) -> Result<bool> { Ok(false) }
    fn debug_build(&self) -> bool { self.debug_build }
    fn remote_input_enabled(&self) -> bool { false }
}

/// Original Shade dispatch with the real lockscreen subtree and collapsed bar.
pub(crate) struct ShadeInput {
    same: LocalWeak<Self>,
    keyguard: Weak<StatusBarKeyguardViewManager>,
    bar: Arc<StatusBarStateController>,
    expansion: Arc<ShadeExpansionStateManager>,
    status_window: Weak<StatusBarWindowController>,
    window_state: Arc<StatusBarWindowStateController>,
    forwarded: RefCell<Option<MotionEvent>>,
    swipe: Cell<Option<ShadeSwipe>>,
    awaiting_focus_transfer: Cell<bool>,
    retired: Cell<bool>,
}

#[derive(Clone, Copy)]
struct ShadeSwipe {
    pointer: i32,
    origin: [f32; 2],
    slop: f32,
}

impl ShadeSwipe {
    fn new(view: &View, event: BorrowedMotionEvent<'_>) -> Result<Self> {
        let configuration = native_view_configuration_client::ViewConfiguration::get(&view.context()?)?;
        Ok(Self {
            pointer: event.pointer_id(0)?,
            origin: [event.raw_x()?, event.raw_y()?],
            slop: configuration.scaled_touch_slop()? as f32,
        })
    }

    fn moved(&self, event: BorrowedMotionEvent<'_>, downward: bool, distance: f32) -> Result<bool> {
        if event.pointer_count()? != 1 || event.pointer_id(0)? != self.pointer { return Ok(false); }
        let delta = event.raw_y()? - self.origin[1];
        let vertical = if downward { delta } else { -delta };
        Ok(vertical >= self.slop * distance && vertical >= (event.raw_x()? - self.origin[0]).abs())
    }
}

impl ShadeInput {
    pub(crate) fn new(keyguard: &Arc<StatusBarKeyguardViewManager>, bar: Arc<StatusBarStateController>,
        expansion: Arc<ShadeExpansionStateManager>, status_window: &Arc<StatusBarWindowController>,
        window_state: Arc<StatusBarWindowStateController>) -> Rc<Self> {
        Rc::new_cyclic(|same| Self { same: same.clone(), keyguard: Arc::downgrade(keyguard), bar, expansion,
            status_window: Arc::downgrade(status_window), window_state,
            forwarded: RefCell::new(None), swipe: Cell::new(None),
            awaiting_focus_transfer: Cell::new(false), retired: Cell::new(false) })
    }

    pub(crate) fn start_focus_transfer(&self) -> Result {
        if self.unlocked()? && !self.visible_unlocked_shade()? {
            self.show_unlocked_shade(true)?;
            self.awaiting_focus_transfer.set(true);
        }
        Ok(())
    }

    pub(crate) fn finish_focus_transfer(&self, cancel: bool) -> Result {
        if self.awaiting_focus_transfer.replace(false) && cancel && !self.retired.get() {
            self.show_unlocked_shade(false)?;
        }
        Ok(())
    }

    fn keyguard(&self) -> Result<Arc<StatusBarKeyguardViewManager>> {
        self.keyguard.upgrade().ok_or_else(null_pointer_failure)
    }

    fn status_bar_view(&self) -> Result<Option<ViewResult>> {
        let window = self.status_window.upgrade().ok_or_else(null_pointer_failure)?;
        window.window_view().with_rooted(|root| root.view().find_view_by_id(STATUS_BAR_VIEW as i32))
    }

    fn send_to_status_bar(&self, event: &BorrowedMotionEvent) -> Result<bool> {
        self.status_bar_view()?.map_or(Ok(false), |bar| bar.view().dispatch_touch_event(*event))
    }

    fn cancel_forwarded(&self) -> Result {
        let previous = self.forwarded.borrow_mut().take();
        let Some(previous) = previous else { return Ok(()); };
        let event = previous.borrowed();
        let result = event.set_action(3 /* ACTION_CANCEL */)
            .and_then(|()| self.send_to_status_bar(&event).map(|_| ()));
        result.and(previous.recycle())
    }

    fn unlocked(&self) -> Result<bool> {
        let keyguard = self.keyguard()?;
        Ok(!self.retired.get() && !self.bar.is_dozing() && !keyguard.is_showing() && !keyguard.is_exiting())
    }

    fn show_unlocked_shade(&self, show: bool) -> Result {
        let shade = self.keyguard()?.notification_shade_window()?;
        if show && !self.unlocked()? { return Ok(()); }
        shade.set_unlocked_shade_visible(show)?;
        let fraction = if show { 1.0 } else { 0.0 };
        self.expansion.on_panel_expansion_changed(crate::shade_expansion_state_manager::ExpansionChange {
            fraction, expanded: show, tracking: false, drag_down_px: 0.0,
        })?;
        self.expansion.on_shade_expansion_fully_changed(show)
    }

    fn visible_unlocked_shade(&self) -> Result<bool> {
        if !self.unlocked()? { return Ok(false); }
        self.keyguard()?.notification_shade_window()?.unlocked_shade_visible()
    }
}

struct StatusBarTouch(LocalWeak<ShadeInput>);

impl TouchAction for StatusBarTouch {
    fn touch(&self, view: ScopedViewResult<'_>, event: BorrowedMotionEvent<'_>,
        _: TouchDispatch<'_>) -> Result<bool> {
        let Some(shade) = self.0.upgrade() else { return Ok(false); };
        if !shade.unlocked()? || !shade.window_state.window_is_showing() {
            shade.swipe.set(None);
            return Ok(false);
        }
        match event.action_masked()? {
            0 => shade.swipe.set(Some(ShadeSwipe::new(view.view(), event)?)),
            1 => {
                if let Some(swipe) = shade.swipe.take() {
                    if swipe.moved(event, true, 3.0)? { shade.show_unlocked_shade(true)?; }
                }
            }
            3 | 5 | 6 => shade.swipe.set(None),
            _ => {}
        }
        Ok(true)
    }
}

impl crate::status_bar_initializer::OnStatusBarViewInitializedListener for ShadeInput {
    fn on_status_bar_view_initialized(&self, view: &View,
        _: &Rc<crate::phone_status_bar_transitions::PhoneStatusBarTransitions>) -> Result {
        view.set_touch_listener(Some(&TouchListener::new(Rc::new(StatusBarTouch(self.same.clone())), None)))
    }

    fn on_status_bar_view_destroyed(&self) -> Result {
        self.swipe.set(None);
        if let Some(view) = self.status_bar_view()? { view.view().set_touch_listener(None)?; }
        Ok(())
    }
}

impl InteractionEventHandler for ShadeInput {
    fn handle_dispatch_touch_event(&self, _view: &View, event: &BorrowedMotionEvent) -> Result<Option<bool>> {
        const ACTION_DOWN: i32 = 0;
        const ACTION_UP: i32 = 1;
        const ACTION_CANCEL: i32 = 3;

        if self.retired.get() { return Ok(Some(false)); }
        let action = event.action_masked()?;
        if self.keyguard()?.is_exiting() && action != ACTION_CANCEL {
            self.cancel_forwarded()?;
            return Ok(Some(false));
        }
        if action == ACTION_DOWN {
            self.cancel_forwarded()?;
            self.awaiting_focus_transfer.set(false);
            if self.expansion.panel_state() != PanelState::Closed {
                return Ok(None);
            }
            let Some(bar) = self.status_bar_view()? else { return Ok(None); };
            let [left, top, right, bottom] = bar.view().bounds()?;
            let mut origin = [0; 2];
            bar.view().location_on_screen(Some(&mut origin))?;
            let x = event.raw_x()?;
            let y = event.raw_y()?;
            let [x0, y0] = origin;
            let (x1, y1) = (x0 + right - left, y0 + bottom - top);
            if x < x0 as f32 || x > x1 as f32 || y < y0 as f32 || y > y1 as f32 {
                return Ok(None);
            }
            if !self.window_state.window_is_showing() { return Ok(Some(true)); }
            self.forwarded.replace(Some(event.copy()?));
        } else if self.forwarded.borrow().is_none() {
            return Ok(None);
        }
        let sent = self.send_to_status_bar(event);
        let recycled = if matches!(action, ACTION_UP | ACTION_CANCEL) {
            self.forwarded.borrow_mut().take().map_or(Ok(()), MotionEvent::recycle)
        } else {
            Ok(())
        };
        let sent = sent?;
        recycled?;
        Ok(Some(sent))
    }

    fn should_intercept_touch_event(&self, event: &BorrowedMotionEvent) -> Result<bool> {
        if !self.visible_unlocked_shade()? { return Ok(false); }
        match event.action_masked()? {
            0 => {
                let view = self.keyguard()?.notification_shade_window()?.view()?.acquire_on_owner()?;
                self.swipe.set(Some(ShadeSwipe::new(view.view(), *event)?));
                Ok(false)
            }
            2 => self.swipe.get().map_or(Ok(false), |swipe| swipe.moved(*event, false, 1.0)),
            3 | 5 | 6 => {
                self.swipe.set(None);
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    fn handle_touch_event(&self, _view: &View, event: &BorrowedMotionEvent) -> Result<bool> {
        if self.visible_unlocked_shade()? {
            match event.action_masked()? {
                1 => {
                    if let Some(swipe) = self.swipe.take() {
                        if swipe.moved(*event, false, 3.0)? { self.show_unlocked_shade(false)?; }
                    }
                }
                3 | 5 | 6 => self.swipe.set(None),
                _ => {}
            }
            return Ok(true);
        }
        Ok(self.bar.is_dozing() && !self.bar.is_pulsing())
    }

    fn dispatch_key_event(&self, event: &BorrowedKeyEvent) -> Result<bool> {
        const KEYCODE_BACK: i32 = 4;
        let (action, code) = event.action_and_code()?;
        if code != KEYCODE_BACK || self.retired.get() { return Ok(false); }
        let keyguard = self.keyguard()?;
        if !keyguard.is_showing() {
            if !self.visible_unlocked_shade()? { return Ok(false); }
            if action == 1 { self.show_unlocked_shade(false)?; }
            return Ok(true);
        }
        if action == 1 /* ACTION_UP */ {
            keyguard.on_back_from_basic_shade()?;
        }
        Ok(true)
    }

    fn retire(&self) -> Result {
        self.retired.set(true);
        self.swipe.set(None);
        self.awaiting_focus_transfer.set(false);
        self.cancel_forwarded()
    }
}
