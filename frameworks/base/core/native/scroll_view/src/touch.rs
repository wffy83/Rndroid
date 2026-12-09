// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ScrollView's touch targets, nested offsets, velocity and stretch on its View owner.

use super::{Fields, ScrollView};
use crate::{
    native_input_event::InputEvent,
    native_motion_event::{MotionEvent, MotionPoint},
    native_strictmode_runtime::{NativeStrictMode, NativeStrictModeSpan},
    native_velocity_tracker::VelocityTracker,
    native_view::{ViewObject, SCROLL_AXIS_VERTICAL},
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, MutexGuard, PoisonError};

const DOWN: i32 = 0;
const UP: i32 = 1;
const MOVE: i32 = 2;
const CANCEL: i32 = 3;
const POINTER_DOWN: i32 = 5;
const POINTER_UP: i32 = 6;
const INVALID_POINTER: i32 = -1;

pub(super) struct TouchState {
    active_pointer: i32,
    last_y: i32,
    dragging: bool,
    nested_y: i32,
    scroll_offset: [i32; 2],
    velocity: Option<Arc<VelocityTracker>>,
    scroll_span: Option<NativeStrictModeSpan>,
}

impl TouchState {
    pub(super) fn new() -> Self {
        Self {
            active_pointer: INVALID_POINTER,
            last_y: 0,
            dragging: false,
            nested_y: 0,
            scroll_offset: [0; 2],
            velocity: None,
            scroll_span: None,
        }
    }
}

impl ScrollView {
    fn scroll_fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn scroll_velocity_tracker(&self) -> Result<Arc<VelocityTracker>, CallbackFailure> {
        if let Some(tracker) = self.scroll_fields().touch.velocity.clone() {
            return Ok(tracker);
        }
        let tracker = VelocityTracker::obtain()?;
        self.scroll_fields().touch.velocity = Some(tracker.clone());
        Ok(tracker)
    }

    pub(super) fn recycle_scroll_velocity_tracker(&self) -> Result<(), CallbackFailure> {
        let tracker = self.scroll_fields().touch.velocity.take();
        if let Some(tracker) = tracker {
            tracker.recycle()?;
        }
        Ok(())
    }

    fn start_scroll_span(&self) -> Result<(), CallbackFailure> {
        if self.scroll_fields().touch.scroll_span.is_none() {
            let span = NativeStrictMode::enter_critical_span(Some("ScrollView-scroll"))
                .map_err(CallbackFailure::new)?;
            self.scroll_fields().touch.scroll_span = Some(span);
        }
        Ok(())
    }

    pub(super) fn finish_scroll_span(&self) {
        let span = self.scroll_fields().touch.scroll_span.take();
        if let Some(span) = span {
            span.finish();
        }
    }

    fn set_scroll_pointer(&self, point: MotionPoint) {
        let mut fields = self.scroll_fields();
        fields.touch.last_y = point.y as i32;
        fields.touch.active_pointer = point.id;
    }

    fn switch_scroll_pointer(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        let index = event.action_index();
        let active = self.scroll_fields().touch.active_pointer;
        if event.point(index)?.id == active {
            self.set_scroll_pointer(event.point(i32::from(index == 0))?);
            if let Some(tracker) = self.scroll_fields().touch.velocity.clone() {
                tracker.clear();
            }
        }
        Ok(())
    }

    fn point_in_scroll_child(&self, point: &MotionPoint) -> Result<bool, CallbackFailure> {
        let Some(child) = self.child()? else {
            return Ok(false);
        };
        let [left, top, right, bottom] = child.view().bounds();
        let scroll_y = self.frame.view().scroll()[1];
        let x = point.x as i32;
        let y = point.y as i32;
        Ok(x >= left
            && x < right
            && y >= top.wrapping_sub(scroll_y)
            && y < bottom.wrapping_sub(scroll_y))
    }

    unsafe fn disallow_ancestor_interception(&self) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.frame.view().parent()? {
            unsafe { parent.request_disallow_intercept_touch_event(true)? };
        }
        Ok(())
    }

    fn spring_back_scroll(&self) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let [x, y] = view.scroll();
        let range = self.scroll_range()?;
        let started = self
            .scroller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spring_back(x, y, 0, 0, 0, range);
        if started {
            view.post_invalidate_on_animation()?;
        }
        Ok(())
    }

    pub(super) unsafe fn intercept_scroll_touch(
        &self,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        if event.action() == MOVE && self.scroll_fields().touch.dragging {
            return Ok(true);
        }
        let group = self.frame.group();
        if unsafe { group.on_intercept_touch_event_super(event)? } {
            return Ok(true);
        }
        let view = self.frame.view();
        if view.scroll()[1] == 0 {
            let offset = unsafe { self.compute_vertical_scroll_offset()? };
            let range = unsafe {
                self.compute_vertical_scroll_range()?
                    .wrapping_sub(self.compute_vertical_scroll_extent()?)
            };
            if range == 0 || offset >= range.wrapping_sub(1) {
                return Ok(false);
            }
        }

        match event.action_masked() {
            MOVE => {
                let (pointer, last_y) = {
                    let fields = self.scroll_fields();
                    (fields.touch.active_pointer, fields.touch.last_y)
                };
                if pointer != INVALID_POINTER {
                    if let Some(point) =
                        Self::scroll_point(event, pointer, "onInterceptTouchEvent")?
                    {
                        let y = point.y as i32;
                        if y.wrapping_sub(last_y).wrapping_abs() > self.touch_slop
                            && group.nested_scroll_axes() & SCROLL_AXIS_VERTICAL == 0
                        {
                            {
                                let mut fields = self.scroll_fields();
                                fields.touch.dragging = true;
                                fields.touch.last_y = y;
                            }
                            self.scroll_velocity_tracker()?.add_movement(Some(event))?;
                            self.scroll_fields().touch.nested_y = 0;
                            self.start_scroll_span()?;
                            unsafe { self.disallow_ancestor_interception()? };
                        }
                    }
                }
            }
            DOWN => {
                let point = event.point(0)?;
                if self.point_in_scroll_child(&point)? {
                    let displacement = point.x / view.width() as f32;
                    self.set_scroll_pointer(point);
                    let tracker = self.scroll_velocity_tracker()?;
                    tracker.clear();
                    tracker.add_movement(Some(event))?;
                    let running = {
                        let mut scroller =
                            self.scroller.lock().unwrap_or_else(PoisonError::into_inner);
                        scroller.compute_scroll_offset()?;
                        !scroller.is_finished()
                    };
                    let top = !self.top.is_finished();
                    let bottom = !self.bottom.is_finished();
                    let dragging = running || top || bottom;
                    self.scroll_fields().touch.dragging = dragging;
                    if top {
                        self.top.on_pull_distance(0.0, displacement);
                    }
                    if bottom {
                        self.bottom.on_pull_distance(0.0, 1.0 - displacement);
                    }
                    if dragging {
                        self.start_scroll_span()?;
                    }
                    unsafe { view.start_nested_scroll(SCROLL_AXIS_VERTICAL)? };
                } else {
                    self.scroll_fields().touch.dragging = false;
                    self.recycle_scroll_velocity_tracker()?;
                }
            }
            UP | CANCEL => {
                {
                    let mut fields = self.scroll_fields();
                    fields.touch.dragging = false;
                    fields.touch.active_pointer = INVALID_POINTER;
                }
                self.recycle_scroll_velocity_tracker()?;
                self.spring_back_scroll()?;
                unsafe { view.stop_nested_scroll()? };
            }
            POINTER_UP => self.switch_scroll_pointer(event)?,
            _ => {}
        }
        Ok(self.scroll_fields().touch.dragging)
    }

    fn scroll_point(
        event: &MotionEvent,
        pointer: i32,
        method: &str,
    ) -> Result<Option<MotionPoint>, CallbackFailure> {
        let index = event.find_pointer_index(pointer);
        if index >= 0 {
            return event.point(index).map(Some);
        }
        crate::native_log_output::error(
            crate::native_log_output::MAIN,
            "ScrollView",
            &format!("Invalid pointerId={pointer} in {method}"),
        );
        Ok(None)
    }

    pub(super) unsafe fn handle_scroll_touch(
        &self,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        self.scroll_velocity_tracker()?;
        let adjusted = event.copy_event();
        let action = event.action_masked();
        let offset = {
            let mut fields = self.scroll_fields();
            if action == DOWN {
                fields.touch.nested_y = 0;
            }
            fields.touch.nested_y
        };
        adjusted.offset_location(0.0, offset as f32);
        let result = unsafe { self.apply_scroll_touch(event, action, &adjusted) };
        let recycled = adjusted.recycle();
        let handled = result?;
        recycled?;
        Ok(handled)
    }

    unsafe fn apply_scroll_touch(
        &self,
        event: &MotionEvent,
        action: i32,
        adjusted: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        let dragging = self.scroll_fields().touch.dragging;
        match action {
            DOWN => {
                if self.frame.group().child_count() == 0 {
                    return Ok(false);
                }
                let running = !self
                    .scroller
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_finished();
                if running {
                    unsafe { self.disallow_ancestor_interception()? };
                }
                let aborted = {
                    let mut scroller = self.scroller.lock().unwrap_or_else(PoisonError::into_inner);
                    let running = !scroller.is_finished();
                    if running {
                        scroller.abort_animation();
                    }
                    running
                };
                if aborted {
                    self.finish_fling_span();
                }
                self.set_scroll_pointer(event.point(0)?);
                unsafe {
                    self.frame
                        .view()
                        .start_nested_scroll(SCROLL_AXIS_VERTICAL)?
                };
            }
            MOVE => {
                let pointer = self.scroll_fields().touch.active_pointer;
                if let Some(point) = Self::scroll_point(event, pointer, "onTouchEvent")? {
                    unsafe { self.drag_scroll_touch(point, adjusted)? };
                }
            }
            UP if dragging => {
                let tracker = self.scroll_velocity_tracker()?;
                tracker.compute_current_velocity(1000, self.maximum_velocity as f32);
                let pointer = self.scroll_fields().touch.active_pointer;
                let velocity = tracker.axis_velocity(1, pointer) as i32;
                let moved = if velocity.wrapping_abs() > self.minimum_velocity {
                    unsafe { self.fling_with_nested_dispatch(velocity.wrapping_neg()) }
                } else {
                    self.spring_back_scroll()
                };
                moved.and(self.finish_drag_scroll())?;
            }
            CANCEL if dragging && self.frame.group().child_count() > 0 => {
                self.spring_back_scroll().and(self.finish_drag_scroll())?;
            }
            POINTER_DOWN => self.set_scroll_pointer(event.point(event.action_index())?),
            POINTER_UP => {
                self.switch_scroll_pointer(event)?;
                let pointer = self.scroll_fields().touch.active_pointer;
                self.scroll_fields().touch.last_y =
                    event.point(event.find_pointer_index(pointer))?.y as i32;
            }
            _ => {}
        }
        if let Some(tracker) = self.scroll_fields().touch.velocity.clone() {
            tracker.add_movement(Some(adjusted))?;
        }
        Ok(true)
    }

    unsafe fn drag_scroll_touch(
        &self,
        point: MotionPoint,
        adjusted: &MotionEvent,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let y = point.y as i32;
        let (mut delta, mut offset) = {
            let fields = self.scroll_fields();
            (
                fields.touch.last_y.wrapping_sub(y),
                fields.touch.scroll_offset,
            )
        };
        let mut consumed = [0; 2];
        let parent_consumed = unsafe {
            view.dispatch_nested_pre_scroll([0, delta], Some(&mut consumed), Some(&mut offset))?
        };
        self.scroll_fields().touch.scroll_offset = offset;
        if parent_consumed {
            delta = delta.wrapping_sub(consumed[1]);
            self.offset_scroll_velocity(adjusted, offset[1]);
        }
        if !self.scroll_fields().touch.dragging && delta.wrapping_abs() > self.touch_slop {
            unsafe { self.disallow_ancestor_interception()? };
            self.scroll_fields().touch.dragging = true;
            delta = delta.wrapping_sub(delta.signum().wrapping_mul(self.touch_slop));
        }
        if !self.scroll_fields().touch.dragging {
            return Ok(());
        }
        self.scroll_fields().touch.last_y = y.wrapping_sub(offset[1]);

        let old_y = view.scroll()[1];
        let range = self.scroll_range()?;
        let mode = view.over_scroll_mode();
        let can_overscroll = mode == 0 || (mode == 1 && range > 0);
        let displacement = point.x / view.width() as f32;
        let height = view.height() as f32;
        if can_overscroll {
            let unstretched = if delta < 0 && self.bottom.distance() != 0.0 {
                height
                    * self
                        .bottom
                        .on_pull_distance(delta as f32 / height, 1.0 - displacement)
            } else if delta > 0 && self.top.distance() != 0.0 {
                -height
                    * self
                        .top
                        .on_pull_distance(delta.wrapping_neg() as f32 / height, displacement)
            } else {
                0.0
            };
            delta = delta.wrapping_sub(crate::native_java_math::round_float(unstretched));
        }
        let requested = old_y.wrapping_add(delta);
        unsafe { self.over_scroll_vertically(requested, range, self.overscroll_distance)? };

        let consumed = view.scroll()[1].wrapping_sub(old_y);
        let unconsumed = delta.wrapping_sub(consumed);
        let dispatched = unsafe {
            view.dispatch_nested_scroll([0, consumed], [0, unconsumed], Some(&mut offset))?
        };
        self.scroll_fields().touch.scroll_offset = offset;
        if dispatched {
            {
                let mut fields = self.scroll_fields();
                fields.touch.last_y = fields.touch.last_y.wrapping_sub(offset[1]);
            }
            self.offset_scroll_velocity(adjusted, offset[1]);
        } else if can_overscroll && delta != 0 {
            if requested < 0 {
                self.top
                    .on_pull_distance(delta.wrapping_neg() as f32 / height, displacement);
                if !self.bottom.is_finished() {
                    self.bottom.on_release();
                }
            } else if requested > range {
                self.bottom
                    .on_pull_distance(delta as f32 / height, 1.0 - displacement);
                if !self.top.is_finished() {
                    self.top.on_release();
                }
            }
            if view.over_scroll_mode() != 2
                && (!self.top.is_finished() || !self.bottom.is_finished())
            {
                view.post_invalidate_on_animation()?;
            }
        }
        Ok(())
    }

    fn offset_scroll_velocity(&self, event: &MotionEvent, offset: i32) {
        event.offset_location(0.0, offset as f32);
        let mut fields = self.scroll_fields();
        fields.touch.nested_y = fields.touch.nested_y.wrapping_add(offset);
    }

    fn finish_drag_scroll(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.scroll_fields();
            fields.touch.dragging = false;
            fields.touch.active_pointer = INVALID_POINTER;
        }
        let recycled = self.recycle_scroll_velocity_tracker();
        if self.frame.view().over_scroll_mode() != 2 {
            self.top.on_release();
            self.bottom.on_release();
        }
        self.finish_scroll_span();
        recycled
    }
}
