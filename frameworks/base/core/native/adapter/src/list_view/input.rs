// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView's touch dispatch and its owner-Looper press actions.

use super::{
    super::view::INVALID_POSITION,
    scroll_listener::{FLING, IDLE, TOUCH_SCROLL},
    LayoutMode, ListView, Result, ViewObject, ViewReference, TOUCH_MODE_DONE_WAITING,
    TOUCH_MODE_DOWN, TOUCH_MODE_FLING, TOUCH_MODE_OVERFLING, TOUCH_MODE_OVERSCROLL,
    TOUCH_MODE_REST, TOUCH_MODE_SCROLL, TOUCH_MODE_TAP,
};
use crate::{
    native_choreographer::RunnableCallback,
    native_input_event::InputEvent,
    native_motion_event::{MotionEvent, MotionPoint},
    native_strictmode_runtime::{NativeStrictMode, NativeStrictModeSpan},
    native_velocity_tracker::VelocityTracker,
    native_view::{
        object_owner::check_ui_owner, with_drawable, DrawableReference, QueuedActionRoot, QueuedViewAction,
    },
    native_view_configuration::ViewConfiguration,
};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Weak};

const DOWN: i32 = 0;
const UP: i32 = 1;
const MOVE: i32 = 2;
const CANCEL: i32 = 3;
const POINTER_DOWN: i32 = 5;
const POINTER_UP: i32 = 6;
pub(super) const INVALID_POINTER: i32 = -1;
const NO_LAST_Y: i32 = i32::MIN;

pub(super) struct InputState {
    pub(super) active_pointer: i32,
    motion: [i32; 2],
    last_y: i32,
    correction: i32,
    nested_y_offset: i32,
    long_pressed: bool,
    pub(super) tracker: Option<Arc<VelocityTracker>>,
    press: Option<Weak<InputAction>>,
    key_long_press: Option<Weak<InputAction>>,
    release: Option<Weak<InputAction>>,
    /// Flywheel timer / weak queued action / fling takeover / cancel, delivery or detach.
    flywheel: Option<Weak<InputAction>>,
    scroll_span: Option<NativeStrictModeSpan>,
    fast_scroll_hide: Option<Weak<InputAction>>,
    pub(super) fling: Option<Box<super::fling::Fling>>,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            active_pointer: INVALID_POINTER,
            motion: [0; 2],
            last_y: NO_LAST_Y,
            correction: 0,
            nested_y_offset: 0,
            long_pressed: false,
            tracker: None,
            press: None,
            key_long_press: None,
            release: None,
            flywheel: None,
            scroll_span: None,
            fast_scroll_hide: None,
            fling: None,
        }
    }
}

impl Drop for InputState {
    fn drop(&mut self) {
        if let Some(span) = self.scroll_span.take() {
            span.finish();
        }
    }
}

impl InputState {
    fn slot(&mut self, kind: &Kind) -> &mut Option<Weak<InputAction>> {
        match kind {
            Kind::Release { .. } => &mut self.release,
            Kind::KeyLongPress(_) => &mut self.key_long_press,
            Kind::Flywheel => &mut self.flywheel,
            Kind::FastScrollHide => &mut self.fast_scroll_hide,
            Kind::SetFastScroll { .. } | Kind::ClearScrollingCache => {
                unreachable!("this action has its own View queue lifecycle")
            }
            _ => &mut self.press,
        }
    }
}

pub(super) enum Kind {
    Tap([f32; 2]),
    LongPress { point: [f32; 2], attach_count: i32 },
    KeyLongPress(i32),
    /// The Runnable retains the same pressed row. ListView only stores a weak
    /// reference to this action while the original Handler owns the posting.
    Release {
        row: ViewReference,
        position: i32,
        attach_count: i32,
    },
    Frame,
    PositionScroll,
    StartPositionScroll(super::position_scroller::PositionRequest),
    Flywheel,
    FastScrollHide,
    ClearScrollingCache,
    SetFastScroll {
        always: bool,
        value: bool,
    },
}

pub(super) struct InputAction {
    same: Weak<Self>,
    list: Weak<ListView>,
    token: CallbackToken,
    kind: Kind,
    frame: Option<RunnableCallback>,
}

impl InputAction {
    pub(super) fn new(list: Weak<ListView>, kind: Kind) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let frame = matches!(kind, Kind::Frame | Kind::PositionScroll).then(|| {
                let action = same.clone();
                RunnableCallback::new(move || {
                    if let Some(action) = action.upgrade() {
                        // Choreographer dispatches on the accepting View's Looper.
                        unsafe { action.run()? };
                    }
                    Ok(())
                })
            });
            Self {
                same: same.clone(),
                list,
                token: CallbackToken::new(),
                kind,
                frame,
            }
        })
    }
}

impl QueuedViewAction for InputAction {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let source = self
            .list
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .base
            .view()
            .reference()?;
        let action = self
            .same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(QueuedActionRoot::with_callback_source(
            action,
            source.callback_source(),
        )))
    }

    fn choreographer_callback(&self) -> Option<&RunnableCallback> {
        self.frame.as_ref()
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(list) = self.list.upgrade() else {
            return Ok(());
        };
        check_ui_owner(list.base.view())?;
        if let Kind::SetFastScroll { always, value } = self.kind {
            return unsafe { list.apply_fast_scroll(always, value) };
        }
        if matches!(self.kind, Kind::Frame) {
            return unsafe { list.run_fling_frame(self) };
        }
        if matches!(self.kind, Kind::PositionScroll) {
            return unsafe { list.run_position_scroll(self) };
        }
        if let Kind::StartPositionScroll(request) = self.kind {
            return unsafe { list.smooth_scroll_to(request) };
        }
        if matches!(self.kind, Kind::ClearScrollingCache) {
            return unsafe { list.finish_scrolling_cache() };
        }
        let is_pending = {
            let mut state = list.state();
            let slot = state.input.slot(&self.kind);
            let pending = slot.as_ref().is_some_and(|press| press.ptr_eq(&self.same));
            // CheckForKeyLongPress can be posted more than once with the same
            // identity. Leave it removable while another post is still queued.
            if pending && !matches!(self.kind, Kind::KeyLongPress(_)) {
                *slot = None;
            }
            pending
        };
        if !is_pending || !list.accepts_touch() {
            return Ok(());
        }
        match &self.kind {
            Kind::Tap(point) => unsafe { list.check_tap(*point) },
            Kind::LongPress { point, attach_count } => unsafe { list.check_long_press(*point, *attach_count) },
            Kind::KeyLongPress(attach_count) => unsafe { list.check_key_long_press(*attach_count) },
            Kind::Flywheel => unsafe { list.check_flywheel(self.same.upgrade()) },
            Kind::FastScrollHide => unsafe { list.hide_fast_scroll() },
            Kind::SetFastScroll { .. } => unreachable!(),
            Kind::Release { row, position, attach_count } => unsafe {
                list.state().touch_mode = TOUCH_MODE_REST;
                list.press_row(Some(row), false)?;
                if list.accepts_touch() { list.click_motion_row(*position, *attach_count)?; }
                Ok(())
            },
            Kind::Frame | Kind::PositionScroll | Kind::StartPositionScroll(_) | Kind::ClearScrollingCache => unreachable!(),
        }
    }
}

impl ListView {
    fn accepts_touch(&self) -> bool {
        !self.state().is_detaching && self.base.view().is_attached_to_window()
    }

    pub(super) unsafe fn intercept_list_touch(&self, event: &MotionEvent) -> Result<bool> {
        self.stop_position_scroll()?;
        if !self.accepts_touch() {
            return Ok(false);
        }
        if unsafe { self.intercept_fast_scroll(event)? } {
            return Ok(true);
        }
        match event.action_masked() {
            DOWN => {
                let point = event.point(0)?;
                let mode = self.state().touch_mode;
                if matches!(mode, TOUCH_MODE_OVERSCROLL | TOUCH_MODE_OVERFLING) {
                    self.state().input.correction = 0;
                    return Ok(true);
                }
                let position = self.find_motion_row(point.y as i32)?;
                let stretched = self.touch_stops_stretch()?;
                if mode != TOUCH_MODE_FLING && position >= 0 && !stretched {
                    self.set_motion_point(&point, position, NO_LAST_Y)?;
                    self.state().touch_mode = TOUCH_MODE_DOWN;
                    unsafe { self.clear_scrolling_cache()? };
                } else {
                    self.state().input.active_pointer = point.id;
                }
                let tracker = self.velocity_tracker()?;
                tracker.clear();
                tracker.add_movement(Some(event))?;
                self.state().input.nested_y_offset = 0;
                unsafe {
                    self.base
                        .view()
                        .start_nested_scroll(crate::native_view::SCROLL_AXIS_VERTICAL)?
                };
                Ok(mode == TOUCH_MODE_FLING || stretched)
            }
            MOVE if self.state().touch_mode == TOUCH_MODE_DOWN => {
                let point = self.active_point(event)?;
                self.velocity_tracker()?.add_movement(Some(event))?;
                unsafe { self.start_touch_scroll(&point, None) }
            }
            UP | CANCEL => {
                unsafe { self.cancel_pending_press()? };
                self.state().touch_mode = TOUCH_MODE_REST;
                self.release_velocity_tracker()?;
                self.report_scroll_state(IDLE)?;
                unsafe { self.base.view().stop_nested_scroll()? };
                Ok(false)
            }
            POINTER_UP => {
                self.switch_pointer(event, true)?;
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    pub(super) unsafe fn on_list_touch(&self, event: &MotionEvent) -> Result<bool> {
        let view = self.base.view();
        if !view.is_enabled() {
            return Ok(view.is_clickable() || view.is_long_clickable());
        }
        self.stop_position_scroll()?;
        if !self.accepts_touch() {
            return Ok(false);
        }
        let has_parent =
            unsafe { view.start_nested_scroll(crate::native_view::SCROLL_AXIS_VERTICAL)? };
        if unsafe { self.touch_fast_scroll(event)? } {
            return Ok(true);
        }
        let tracker = self.velocity_tracker()?;
        let action = event.action_masked();
        if action == DOWN {
            self.state().input.nested_y_offset = 0;
        }
        let offset = self.state().input.nested_y_offset;
        let adjusted = (has_parent || offset != 0).then(|| {
            let copy = event.copy_event();
            copy.offset_location(0.0, offset as f32);
            copy
        });
        let result: Result<()> = (|| {
            match action {
                DOWN => unsafe { self.touch_down(event)? },
                MOVE => unsafe { self.touch_move(self.active_point(event)?, adjusted.as_deref())? },
                UP => unsafe { self.touch_up(event.point(0)?, &tracker)? },
                CANCEL => unsafe { self.touch_cancel()? },
                POINTER_DOWN => self.switch_pointer(event, false)?,
                POINTER_UP => self.switch_pointer(event, true)?,
                _ => {}
            }
            let current = self.state().input.tracker.clone();
            if let Some(current) = current {
                current.add_movement(Some(adjusted.as_deref().unwrap_or(event)))?;
            }
            Ok(())
        })();
        if result.is_err() {
            self.finish_scroll_span();
        }
        result.and(adjusted.map_or(Ok(()), |event| event.recycle()))?;
        Ok(true)
    }

    unsafe fn touch_down(&self, event: &MotionEvent) -> Result<()> {
        let point = event.point(0)?;
        self.state().input.long_pressed = false;
        unsafe { self.cancel_pending_press()? };
        self.hide_selector()?;
        let mode = self.state().touch_mode;
        let stretched = self.stop_stretch(point.x);
        let mut position = unsafe { self.point_to_position(point.x as i32, point.y as i32)? };
        if mode == TOUCH_MODE_FLING && !self.base.state().data_changed {
            unsafe { self.create_scrolling_cache()? };
            position = self.find_motion_row(point.y as i32)?;
            self.set_motion_point(&point, position, point.y as i32)?;
            self.state().touch_mode = TOUCH_MODE_SCROLL;
            unsafe { self.schedule_flywheel()? };
            return Ok(());
        }
        if matches!(
            mode,
            TOUCH_MODE_FLING | TOUCH_MODE_OVERFLING | TOUCH_MODE_OVERSCROLL
        ) || stretched
        {
            self.cancel_fling()?;
            position = self.find_motion_row(point.y as i32)?;
            self.set_motion_point(&point, position, point.y as i32)?;
            self.state().touch_mode = if self.base.view().scroll()[1] == 0 {
                TOUCH_MODE_SCROLL
            } else {
                TOUCH_MODE_OVERSCROLL
            };
            self.report_scroll_state(TOUCH_SCROLL)?;
            return Ok(());
        }
        let data_changed = self.base.state().data_changed;
        let enabled = !data_changed && position >= 0
            && self.binding.required_adapter()?.is_enabled(position)?;
        if enabled {
            self.state().touch_mode = TOUCH_MODE_DOWN;
            unsafe {
                self.schedule_press(
                    Kind::Tap([point.x, point.y]),
                    ViewConfiguration::tap_timeout(),
                )?
            };
        }
        self.set_motion_point(&point, position, NO_LAST_Y)?;
        if self.state().touch_mode == TOUCH_MODE_DOWN && position != INVALID_POSITION
            && unsafe { self.base.view().perform_button_action_on_touch_down(event, [point.x, point.y])? }
        {
            unsafe { self.cancel_pending_press()?; }
        }
        Ok(())
    }

    pub(super) unsafe fn on_list_button_press(&self, event: &MotionEvent) -> Result<()> {
        use crate::native_view::generic_motion::{BUTTON_SECONDARY, BUTTON_STYLUS_PRIMARY, SOURCE_CLASS_POINTER};
        if event.source() & SOURCE_CLASS_POINTER == 0
            || !matches!(event.action_button(), BUTTON_SECONDARY | BUTTON_STYLUS_PRIMARY)
            || !matches!(self.state().touch_mode, TOUCH_MODE_DOWN | TOUCH_MODE_TAP)
            || self.binding.choices().mode != super::choice::MULTIPLE_MODAL
            || self.choice_mode_active().is_some()
        {
            return Ok(());
        }
        let Some(row) = self.motion_row()? else { return Ok(()); };
        let position = self.state().motion_position;
        let id = self.binding.required_adapter()?.item_id(position)?;
        if unsafe { self.call_long_click(Some(&row), position, id, None)? } {
            self.state().touch_mode = TOUCH_MODE_REST;
            unsafe {
                self.set_pressed(false)?;
                row.allocation()?.set_pressed(false)?;
                self.cancel_pending_press()?;
            }
        }
        Ok(())
    }

    unsafe fn touch_move(&self, point: MotionPoint, adjusted: Option<&MotionEvent>) -> Result<()> {
        if self.state().input.long_pressed {
            return Ok(());
        }
        if self.base.state().data_changed {
            unsafe { self.layout_children()? };
        }
        let mode = self.state().touch_mode;
        match mode {
            TOUCH_MODE_DOWN | TOUCH_MODE_TAP | TOUCH_MODE_DONE_WAITING => {
                if unsafe { self.start_touch_scroll(&point, adjusted)? } {
                    return Ok(());
                }
                let row = self.motion_row()?;
                if !self
                    .base
                    .view()
                    .point_in_view(point.x, point.y, self.touch_slop as f32)
                {
                    self.state().touch_mode = TOUCH_MODE_DONE_WAITING;
                    unsafe {
                        self.cancel_pending_press()?;
                        self.press_row(row.as_ref(), false)?;
                    }
                } else if let Some(row) = row {
                    unsafe { self.row_hotspot(&row, [point.x, point.y])? };
                }
            }
            TOUCH_MODE_SCROLL | TOUCH_MODE_OVERSCROLL => unsafe {
                self.scroll_touch(&point, adjusted)?
            },
            _ => {}
        }
        Ok(())
    }

    unsafe fn touch_up(&self, point: MotionPoint, tracker: &VelocityTracker) -> Result<()> {
        let (mode, pointer) = {
            let state = self.state();
            (state.touch_mode, state.input.active_pointer)
        };
        let result = (|| match mode {
            TOUCH_MODE_DOWN | TOUCH_MODE_TAP | TOUCH_MODE_DONE_WAITING => unsafe {
                self.finish_tap(point, mode)
            },
            TOUCH_MODE_SCROLL if self.base.group().child_count() > 0 => {
                tracker.compute_current_velocity(1000, self.maximum_velocity as f32);
                let scale = self.state().velocity_scale;
                let velocity = ((tracker.axis_velocity(1, pointer) * scale) as i32).wrapping_neg();
                if velocity.unsigned_abs() > self.minimum_velocity as u32 {
                    unsafe { self.release_touch_fling(velocity) }
                } else {
                    unsafe { self.end_touch_scroll() }
                }
            }
            TOUCH_MODE_OVERSCROLL => {
                tracker.compute_current_velocity(1000, self.maximum_velocity as f32);
                let velocity = (tracker.axis_velocity(1, pointer) as i32).wrapping_neg();
                self.report_scroll_state(FLING)?;
                if velocity.unsigned_abs() > self.minimum_velocity as u32 {
                    unsafe { self.begin_overfling(velocity) }
                } else {
                    unsafe { self.spring_back() }
                }
            }
            _ => unsafe { self.end_touch_scroll() },
        })();
        self.release_edges();
        let tracker = self.release_velocity_tracker();
        self.finish_scroll_span();
        result.and(tracker)
    }

    unsafe fn touch_cancel(&self) -> Result<()> {
        let mode = self.state().touch_mode;
        let result = match mode {
            TOUCH_MODE_OVERSCROLL => unsafe { self.spring_back() },
            TOUCH_MODE_OVERFLING => Ok(()),
            _ => {
                self.state().touch_mode = TOUCH_MODE_REST;
                let fling = self.cancel_fling();
                let press = unsafe { self.cancel_pending_press() };
                let row = (|| unsafe { self.press_row(self.motion_row()?.as_ref(), false) })();
                fling
                    .and(press)
                    .and(row)
                    .and(unsafe { self.clear_scrolling_cache() })
            }
        };
        self.release_edges();
        let tracker = self.release_velocity_tracker();
        self.finish_scroll_span();
        result.and(tracker)
    }

    unsafe fn finish_tap(&self, point: MotionPoint, mode: i32) -> Result<()> {
        let position = self.state().motion_position;
        let row = self.motion_row()?;
        if let Some(row) = row {
            if mode != TOUCH_MODE_DOWN {
                unsafe { row.allocation()?.set_pressed(false)? };
            }
            let [left, _, right, _] = self.state().list_padding;
            let in_list =
                point.x > left as f32 && point.x < self.base.view().width().wrapping_sub(right) as f32;
            if in_list && !unsafe { row.allocation()?.has_explicit_focusable()? } {
                let attach_count = self.base.view().window_attach_count();
                self.state().resurrect_to_position = position;
                let mode = self.state().touch_mode;
                if matches!(mode, TOUCH_MODE_DOWN | TOUCH_MODE_TAP) {
                    unsafe { self.cancel_pending_press()? };
                    self.state().layout_mode = LayoutMode::Normal;
                    let data_changed = self.base.state().data_changed;
                    if !data_changed && self.binding.required_adapter()?.is_enabled(position)? {
                        self.state().touch_mode = TOUCH_MODE_TAP;
                        let selected_position = self.state().motion_position;
                        self.base.set_selected_position_int(self, selected_position)?;
                        unsafe {
                            self.layout_children()?;
                            row.allocation()?.set_pressed(true)?;
                            let selector_position = self.state().motion_position;
                            self.position_selector(selector_position, &row)?;
                            self.set_pressed(true)?;
                            let selector = self.state().selector.clone();
                            if let Some(selector) = selector {
                                Self::set_selector_transition(&selector, || Ok(None))?;
                            }
                            self.selector_hotspot([point.x, point.y])?;
                            self.cancel_pending_release(false)?;
                            self.schedule_press(
                                Kind::Release { row, position, attach_count },
                                ViewConfiguration::pressed_state_duration(),
                            )
                        }?;
                        return Ok(());
                    }
                } else {
                    let data_changed = self.base.state().data_changed;
                    if !data_changed && self.binding.required_adapter()?.is_enabled(position)? {
                        unsafe { self.click_motion_row(position, attach_count)? };
                    }
                }
            }
        }
        self.state().touch_mode = TOUCH_MODE_REST;
        unsafe { self.update_selector_state() }
    }

    unsafe fn check_tap(&self, point: [f32; 2]) -> Result<()> {
        if self.state().touch_mode != TOUCH_MODE_DOWN {
            return Ok(());
        }
        self.state().touch_mode = TOUCH_MODE_TAP;
        let Some(row) = self.motion_row()? else {
            return Ok(());
        };
        if unsafe { row.allocation()?.has_explicit_focusable()? } {
            return Ok(());
        }
        self.state().layout_mode = LayoutMode::Normal;
        if self.base.state().data_changed {
            self.state().touch_mode = TOUCH_MODE_DONE_WAITING;
            return Ok(());
        }
        unsafe {
            self.row_hotspot(&row, point)?;
            row.allocation()?.set_pressed(true)?;
            self.set_pressed(true)?;
            self.layout_children()?;
            let position = self.state().motion_position;
            self.position_selector(position, &row)?;
            self.refresh_drawable_state()?;
        }
        let timeout = ViewConfiguration::long_press_timeout()?;
        let long_clickable = self.base.view().is_long_clickable();
        let selector = self.state().selector.clone();
        if let Some(selector) = selector {
            unsafe { Self::set_selector_transition(&selector, || Ok(long_clickable.then_some(timeout)))?; }
        }
        unsafe { self.selector_hotspot(point)?; }
        if long_clickable {
            let attach_count = self.base.view().window_attach_count();
            unsafe {
                self.schedule_press(Kind::LongPress { point, attach_count }, timeout)?
            };
        } else {
            self.state().touch_mode = TOUCH_MODE_DONE_WAITING;
        }
        Ok(())
    }

    unsafe fn check_long_press(&self, point: [f32; 2], attach_count: i32) -> Result<()> {
        let position = self.state().motion_position;
        let Some(row) = self.motion_row()? else {
            return Ok(());
        };
        let id = self.binding.required_adapter()?.item_id(position)?;
        let point = (point[0] != -1.0 && point[1] != -1.0).then_some(point);
        let data_changed = self.base.state().data_changed;
        let handled = self.base.view().window_attach_count() == attach_count
            && !data_changed
            && unsafe { self.call_long_click(Some(&row), position, id, point)? };
        if handled {
            {
                let mut state = self.state();
                state.input.long_pressed = true;
                state.touch_mode = TOUCH_MODE_REST;
            }
            unsafe {
                self.set_pressed(false)?;
                row.allocation()?.set_pressed(false)
            }
        } else {
            self.state().touch_mode = TOUCH_MODE_DONE_WAITING;
            Ok(())
        }
    }

    pub(super) unsafe fn call_long_click(&self, row: Option<&ViewReference>, position: i32, id: i64,
        point: Option<[f32; 2]>,
    ) -> Result<bool> {
        if self.binding.choices().mode == super::choice::MULTIPLE_MODAL {
            if self.choice_mode_active().is_none() {
                if let Some(_mode) = unsafe { self.start_choice_action_mode()? } {
                    self.set_item_checked(position, true)?;
                    self.base.view().perform_haptic_feedback(0, 0)?;
                }
            }
            return Ok(true);
        }
        let handled = if let Some(listener) = self.base.on_item_long_click_listener() {
            listener.on_item_long_click(&self.base.view().reference()?, row, position, id)?
        } else {
            false
        };
        let handled = handled || unsafe { self.show_long_press_context(row, position, id, point)? };
        if handled {
            self.base.view().perform_haptic_feedback(0, 0)?;
        }
        Ok(handled)
    }

    unsafe fn click_motion_row(&self, position: i32, attach_count: i32) -> Result<()> {
        if self.base.state().data_changed {
            return Ok(());
        }
        let Some(adapter) = self.binding.adapter() else { return Ok(()); };
        if self.base.count() <= 0 || position == INVALID_POSITION || position >= adapter.count()?
            || self.base.view().window_attach_count() != attach_count || !adapter.is_enabled(position)? {
            return Ok(());
        }
        if let Some(row) = self.child(position.wrapping_sub(self.base.first_visible_position()))? {
            let id = adapter.item_id(position)?;
            unsafe { self.perform_list_click(Some(&row), position, id)? };
        }
        Ok(())
    }

    pub(super) unsafe fn press_row(
        &self,
        row: Option<&ViewReference>,
        pressed: bool,
    ) -> Result<()> {
        if let Some(row) = row {
            unsafe { row.allocation()?.set_pressed(pressed)? };
        }
        unsafe {
            self.set_pressed(pressed)?;
            self.update_selector_state()
        }
    }

    unsafe fn row_hotspot(&self, row: &ViewReference, mut point: [f32; 2]) -> Result<()> {
        unsafe {
            self.base
                .group()
                .transform_point_to_child(&mut point, row.view())?;
            row.allocation()?
                .drawable_hotspot_changed(point[0], point[1])
        }
    }

    pub(super) unsafe fn selector_hotspot(&self, point: [f32; 2]) -> Result<()> {
        let selector = self.state().selector.clone();
        if let Some(selector) = selector {
            unsafe {
                with_drawable(&selector, |drawable| {
                    drawable.set_hotspot(point[0], point[1])
                })?
            };
        }
        Ok(())
    }

    pub(super) unsafe fn set_selector_transition(
        selector: &DrawableReference, duration: impl FnOnce() -> Result<Option<i32>>,
    ) -> Result<()> {
        unsafe {
            with_drawable(selector, |drawable| drawable.with_current_transition(|transition| {
                match duration()? {
                    Some(duration) => transition.start_transition(duration),
                    None => transition.reset_transition(),
                }
            }))
        }
    }

    pub(super) unsafe fn schedule_press(&self, kind: Kind, delay: i32) -> Result<()> {
        if matches!(kind, Kind::KeyLongPress(_)) {
            let pending = self.state().input.key_long_press.as_ref().and_then(Weak::upgrade);
            if let Some(action) = pending {
                // Reuse the callback token on this attachment so removeCallbacks
                // retires all posts, including the one from an earlier key press.
                let view = self.base.view().reference()?;
                return unsafe { view.post_queued_action(action, i64::from(delay)) }.map(|_| ());
            }
        }
        let action = InputAction::new(self.same.clone(), kind);
        unsafe { self.post_input_action(action, delay) }
    }

    pub(super) unsafe fn post_input_action(
        &self,
        action: Arc<InputAction>,
        delay: i32,
    ) -> Result<()> {
        let view = self.base.view().reference()?;
        *self.state().input.slot(&action.kind) = Some(Arc::downgrade(&action));
        let posted = unsafe { view.post_queued_action(action.clone(), i64::from(delay)) };
        if !matches!(posted, Ok(true)) {
            let cleared = {
                let mut state = self.state();
                let slot = state.input.slot(&action.kind);
                let current = slot.as_ref().is_some_and(|queued| queued.ptr_eq(&action.same));
                if current { *slot = None; }
                current
            };
            if let (true, Kind::Release { row, .. }) = (cleared, &action.kind) {
                self.state().touch_mode = TOUCH_MODE_REST;
                unsafe { self.press_row(Some(row), false)? };
            }
        }
        posted.map(|_| ())
    }

    pub(super) unsafe fn cancel_pending_press(&self) -> Result<()> {
        let pending = self.state().input.press.take();
        self.remove_press_action(pending)
    }

    pub(super) fn cancel_pending_key_long_press(&self) -> Result<()> {
        let pending = self.state().input.key_long_press.take();
        self.remove_press_action(pending)
    }

    fn remove_press_action(&self, pending: Option<Weak<InputAction>>) -> Result<()> {
        if let Some(action) = pending.and_then(|action| action.upgrade()) {
            self.base
                .view()
                .reference()?
                .remove_queued_action(action.as_ref())?;
        }
        Ok(())
    }

    pub(super) fn cancel_fast_scroll_hide(&self) -> Result<()> {
        let action = self
            .state()
            .input
            .fast_scroll_hide
            .take()
            .and_then(|action| action.upgrade());
        if let Some(action) = action {
            self.base
                .view()
                .reference()?
                .remove_queued_action(action.as_ref())?;
        }
        Ok(())
    }

    unsafe fn schedule_flywheel(&self) -> Result<()> {
        // The original Handler owns the only queued timer. A callback can repost
        // after its current weak slot has been cleared on the same Looper.
        unsafe { self.schedule_press(Kind::Flywheel, 40) }
    }

    pub(super) fn cancel_flywheel(&self) -> Result<()> {
        let pending = self
            .state()
            .input
            .flywheel
            .take()
            .and_then(|action| action.upgrade());
        if let Some(action) = pending {
            self.base
                .view()
                .reference()?
                .remove_queued_action(action.as_ref())?;
        }
        Ok(())
    }

    unsafe fn cancel_pending_release(&self, reset_pressed: bool) -> Result<()> {
        let pending = self
            .state()
            .input
            .release
            .take()
            .and_then(|action| action.upgrade());
        if let Some(action) = pending {
            let removed = self
                .base
                .view()
                .reference()?
                .remove_queued_action(action.as_ref());
            if let (true, Kind::Release { row, .. }) = (reset_pressed, &action.kind) {
                return removed.and(unsafe { self.press_row(Some(row), false) });
            }
            removed?;
        }
        Ok(())
    }

    unsafe fn start_touch_scroll(
        &self,
        point: &MotionPoint,
        adjusted: Option<&MotionEvent>,
    ) -> Result<bool> {
        let delta = (point.y as i32).wrapping_sub(self.state().input.motion[1]);
        let overscroll = self.base.view().scroll()[1] != 0;
        if self.base.group().nested_scroll_axes() & crate::native_view::SCROLL_AXIS_VERTICAL != 0
            || (!overscroll && delta.unsigned_abs() <= self.touch_slop as u32)
        {
            return Ok(false);
        }
        unsafe { self.create_scrolling_cache()? };
        {
            let mut state = self.state();
            state.touch_mode = if overscroll {
                TOUCH_MODE_OVERSCROLL
            } else {
                TOUCH_MODE_SCROLL
            };
            state.input.correction = if overscroll {
                0
            } else {
                delta.signum() * self.touch_slop
            };
        }
        unsafe {
            self.cancel_pending_press()?;
            self.press_row(self.motion_row()?.as_ref(), false)?;
            self.report_scroll_state(TOUCH_SCROLL)?;
            if let Some(parent) = self.base.view().parent()? {
                parent.request_disallow_intercept_touch_event(true)?;
            }
            self.scroll_touch(point, adjusted)?;
        }
        Ok(true)
    }

    unsafe fn scroll_touch(
        &self,
        point: &MotionPoint,
        adjusted: Option<&MotionEvent>,
    ) -> Result<()> {
        let y = point.y as i32;
        let (start, last, correction, position) = {
            let state = self.state();
            (
                state.input.motion[1],
                state.input.last_y,
                state.input.correction,
                state.motion_position,
            )
        };
        let mut delta = y.wrapping_sub(start);
        let mut movement = if last == NO_LAST_Y {
            delta = delta.wrapping_sub(correction);
            delta
        } else {
            y.wrapping_sub(last)
        };
        movement = self.release_drag_glow(movement, point.x)?;
        let view = self.base.view();
        let mut consumed = [0; 2];
        let mut moved = [0; 2];
        let mut corrected_y = y;
        if unsafe {
            view.dispatch_nested_pre_scroll(
                [0, movement.wrapping_neg()],
                Some(&mut consumed),
                Some(&mut moved),
            )?
        } {
            delta = delta.wrapping_add(consumed[1]);
            movement = movement.wrapping_add(consumed[1]);
            corrected_y = corrected_y.wrapping_sub(moved[1]);
            self.offset_velocity_event(adjusted, moved[1]);
        }
        {
            let mut state = self.state();
            if state.touch_mode == TOUCH_MODE_SCROLL && state.input.scroll_span.is_none() {
                state.input.scroll_span = Some(
                    NativeStrictMode::enter_critical_span(Some("AbsListView-scroll"))
                        .map_err(native_handler_runtime::CallbackFailure::new)?,
                );
            }
        }
        let offset = self.base.view().scroll()[1];
        if offset != 0 {
            let remaining = offset.wrapping_sub(movement);
            let reached_rest = remaining == 0 || remaining.signum() != offset.signum();
            let next = if reached_rest {
                0
            } else {
                remaining.clamp(-self.distance, self.distance)
            };
            unsafe { self.set_overscroll(next)? };
            if !reached_rest {
                self.pull_edge(movement, point.x)?;
                self.state().input.last_y = corrected_y;
                return Ok(());
            }
            movement = movement.wrapping_sub(offset);
            self.state().touch_mode = TOUCH_MODE_SCROLL;
        }
        let motion_index = if position >= 0 {
            position.wrapping_sub(self.base.first_visible_position())
        } else {
            (self.base.group().child_count() / 2) as i32
        };
        let old_top = self
            .child(motion_index)?
            .map_or(0, |row| row.view().bounds()[1]);
        if movement != 0 && unsafe { self.track_motion_scroll(delta, movement)? } {
            if let Some(row) = self.child(motion_index)? {
                let overscroll = movement
                    .wrapping_neg()
                    .wrapping_sub(row.view().bounds()[1].wrapping_sub(old_top));
                if unsafe {
                    view.dispatch_nested_scroll(
                        [0, overscroll.wrapping_sub(movement)],
                        [0, overscroll],
                        Some(&mut moved),
                    )?
                } {
                    corrected_y = corrected_y.wrapping_sub(moved[1]);
                    self.offset_velocity_event(adjusted, moved[1]);
                } else if self.can_overscroll()? {
                    if self.distance > 0 {
                        let limit = overscroll.clamp(-self.distance, self.distance);
                        unsafe { self.set_overscroll(limit)? };
                        if limit != overscroll {
                            if let Some(tracker) = self.state().input.tracker.clone() {
                                tracker.clear();
                            }
                        } else {
                            self.state().touch_mode = TOUCH_MODE_OVERSCROLL;
                        }
                    }
                    self.pull_edge(overscroll.wrapping_neg(), point.x)?;
                }
            }
        }
        self.state().input.last_y = corrected_y;
        Ok(())
    }

    fn offset_velocity_event(&self, adjusted: Option<&MotionEvent>, offset: i32) {
        if let Some(event) = adjusted {
            event.offset_location(0.0, offset as f32);
            let mut state = self.state();
            state.input.nested_y_offset = state.input.nested_y_offset.wrapping_add(offset);
        }
    }

    fn find_motion_row(&self, y: i32) -> Result<i32> {
        let count = self.base.group().child_count() as i32;
        let first = self.base.first_visible_position();
        let stack = self.state().stack_from_bottom;
        for offset in 0..count {
            let index = if stack { count - 1 - offset } else { offset };
            let [_, top, _, bottom] = self.child_bounds(index)?;
            if (stack && y >= top) || (!stack && y <= bottom) {
                return Ok(first.wrapping_add(index));
            }
        }
        Ok(INVALID_POSITION)
    }

    fn motion_row(&self) -> Result<Option<ViewReference>> {
        let position = self.state().motion_position;
        self.child(position.wrapping_sub(self.base.first_visible_position()))
    }

    fn set_motion_point(&self, point: &MotionPoint, position: i32, last_y: i32) -> Result<()> {
        let first = self.base.first_visible_position();
        let top = if position >= 0 {
            Some(self.child_bounds(position.wrapping_sub(first))?[1])
        } else {
            None
        };
        let mut state = self.state();
        state.input.active_pointer = point.id;
        state.input.motion = [point.x as i32, point.y as i32];
        state.input.last_y = last_y;
        state.input.correction = 0;
        state.motion_position = position;
        if let Some(top) = top {
            state.motion_view_original_top = top;
        }
        Ok(())
    }

    fn active_point(&self, event: &MotionEvent) -> Result<MotionPoint> {
        let index = event.find_pointer_index(self.state().input.active_pointer);
        let point = event.point(index.max(0))?;
        if index < 0 {
            self.state().input.active_pointer = point.id;
        }
        Ok(point)
    }

    fn switch_pointer(&self, event: &MotionEvent, up: bool) -> Result<()> {
        let index = event.action_index();
        let point = event.point(index)?;
        let point = if up {
            if point.id != self.state().input.active_pointer {
                return Ok(());
            }
            event.point(i32::from(index == 0))?
        } else {
            point
        };
        let position = unsafe { self.point_to_position(point.x as i32, point.y as i32)? };
        self.set_motion_point(&point, position, point.y as i32)
    }

    fn velocity_tracker(&self) -> Result<Arc<VelocityTracker>> {
        let mut state = self.state();
        if let Some(tracker) = state.input.tracker.as_ref() {
            return Ok(tracker.clone());
        }
        let tracker = VelocityTracker::obtain()?;
        state.input.tracker = Some(tracker.clone());
        Ok(tracker)
    }

    fn release_velocity_tracker(&self) -> Result<()> {
        let tracker = {
            let mut state = self.state();
            state.input.active_pointer = INVALID_POINTER;
            state.input.tracker.take()
        };
        if let Some(tracker) = tracker {
            tracker.recycle()?;
        }
        Ok(())
    }

    fn finish_scroll_span(&self) {
        let span = self.state().input.scroll_span.take();
        if let Some(span) = span {
            span.finish();
        }
    }

    pub(super) unsafe fn stop_list_input(&self) -> Result<()> {
        self.state().touch_mode = TOUCH_MODE_REST;
        let press = unsafe { self.cancel_pending_press() };
        let key_long_press = self.cancel_pending_key_long_press();
        let release = unsafe { self.cancel_pending_release(true) };
        let fling = self.cancel_fling();
        let position = self.stop_position_scroll();
        let velocity = self.release_velocity_tracker();
        self.finish_scroll_span();
        self.top.finish();
        self.bottom.finish();
        let reset = (|| unsafe {
            self.press_row(self.motion_row()?.as_ref(), false)?;
            self.set_overscroll(0)
        })();
        press
            .and(key_long_press)
            .and(release)
            .and(fling)
            .and(position)
            .and(velocity)
            .and(reset)
    }

    pub(super) unsafe fn end_touch_scroll(&self) -> Result<()> {
        unsafe { self.finish_touch_scroll(true) }
    }

    pub(super) unsafe fn finish_touch_scroll(&self, report_idle: bool) -> Result<()> {
        self.state().touch_mode = TOUCH_MODE_REST;
        self.cancel_fling()?;
        unsafe {
            self.set_pressed(false)?;
            self.update_selector_state()?;
        }
        if report_idle { self.report_scroll_state(IDLE)?; }
        unsafe { self.clear_scrolling_cache() }
    }
}
