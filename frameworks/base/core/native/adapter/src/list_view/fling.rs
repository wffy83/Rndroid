// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView's OverScroller frames and edge effects on the owning ViewRoot.

use super::{
    input::{InputAction, Kind, INVALID_POINTER},
    scroll_listener::{FLING, IDLE, TOUCH_SCROLL},
    ListView, Result, TOUCH_MODE_FLING, TOUCH_MODE_OVERFLING, TOUCH_MODE_REST,
    TOUCH_MODE_SCROLL,
};
use crate::native_over_scroller::OverScroller;
use crate::native_strictmode_runtime::{NativeStrictMode, NativeStrictModeSpan};
use std::sync::Arc;

pub(super) struct Fling {
    scroller: OverScroller,
    action: Arc<InputAction>,
    generation: u64,
    motion: Option<Motion>,
    span: Option<NativeStrictModeSpan>,
}

struct Motion {
    last_y: i32,
    suppress_idle: bool,
}

impl ListView {
    pub(super) fn set_friction(&self, friction: f32) -> Result<()> {
        self.ensure_fling()?;
        self.state().input.fling.as_mut().expect("fling initialized")
            .scroller.set_friction(friction);
        Ok(())
    }

    pub(super) unsafe fn smooth_scroll_by(
        &self,
        distance: i32,
        duration: i32,
        linear: bool,
        suppress_idle: bool,
    ) -> Result<()> {
        self.ensure_fling()?;
        let first = self.base.first_visible_position();
        let count = self.base.group().child_count() as i32;
        let items = self.base.count();
        let view = self.base.view();
        let [_, top, _, bottom] = view.padding();
        if distance == 0
            || items == 0
            || count == 0
            || (distance < 0 && first == 0 && self.child_bounds(0)?[1] == top)
            || (distance > 0
                && first.wrapping_add(count) == items
                && self.child_bounds(count - 1)?[3] == view.height().wrapping_sub(bottom))
        {
            let report_idle = self
                .state()
                .input
                .fling
                .as_ref()
                .and_then(|fling| fling.motion.as_ref())
                .is_none_or(|motion| !motion.suppress_idle);
            self.state().touch_mode = TOUCH_MODE_REST;
            self.cancel_fling()?;
            if report_idle {
                self.report_scroll_state(IDLE)?;
            }
            return self.stop_position_scroll();
        }
        self.report_scroll_state(FLING)?;
        let initial = if distance < 0 { i32::MAX } else { 0 };
        unsafe {
            self.start_fling_motion(initial, TOUCH_MODE_FLING, suppress_idle, |scroller| {
                scroller.set_linear_interpolation(linear);
                scroller.start_scroll(0, initial, 0, distance, duration);
                Ok(true)
            })?;
        }
        Ok(())
    }

    pub(super) unsafe fn begin_fling(&self, velocity: i32) -> Result<()> {
        self.ensure_fling()?;
        self.report_scroll_state(FLING)?;
        unsafe { self.start_fling(velocity) }
    }

    pub(super) unsafe fn release_touch_fling(&self, velocity: i32) -> Result<()> {
        self.ensure_fling()?;
        for (edge, into_edge) in [
            (&self.top, velocity.wrapping_neg()),
            (&self.bottom, velocity),
        ] {
            if !edge.is_finished()
                && (into_edge > 0
                    || {
                        let stretch_distance = edge.distance() * self.base.view().height() as f32;
                        let state = self.state();
                        let fling = state.input.fling.as_ref().expect("fling initialized");
                        let fling_distance =
                            fling.scroller.spline_fling_distance(into_edge.wrapping_neg()) as f32;
                        fling_distance < stretch_distance
                    })
            {
                edge.on_absorb(into_edge);
                self.base.view().invalidate()?;
                return unsafe { self.end_touch_scroll() };
            }
        }
        // Stretch absorbs or starts locally, before consulting the nested parent.
        if !self.top.is_finished() || !self.bottom.is_finished() {
            return unsafe { self.start_fling(velocity) };
        }
        let view = self.base.view();
        let fling = [0.0, velocity as f32];
        let count = self.base.group().child_count() as i32;
        let first = self.base.first_visible_position();
        let [_, top, _, bottom] = self.state().list_padding;
        let first_top = self.child_bounds(0)?[1];
        let last_bottom = self.child_bounds(count - 1)?[3];
        let at_start = first == 0 && first_top == top.wrapping_sub(self.distance);
        let at_end = first.wrapping_add(count) == self.base.count()
            && last_bottom
                == view
                    .height()
                    .wrapping_sub(bottom)
                    .wrapping_add(self.distance);
        if at_start || at_end {
            unsafe { self.end_touch_scroll()? };
            self.stop_position_scroll()?;
            if !unsafe { view.dispatch_nested_pre_fling(fling)? } {
                unsafe { view.dispatch_nested_fling(fling, false)? };
            }
        } else if unsafe { view.dispatch_nested_pre_fling(fling)? } {
            unsafe { self.end_touch_scroll()? };
        } else {
            self.report_scroll_state(FLING)?;
            unsafe {
                self.start_fling(velocity)?;
                view.dispatch_nested_fling(fling, true)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn start_fling(&self, velocity: i32) -> Result<()> {
        let start = if velocity < 0 { i32::MAX } else { 0 };
        unsafe {
            self.start_fling_motion(start, TOUCH_MODE_FLING, false, |scroller| {
                scroller.set_linear_interpolation(false);
                scroller.fling(0, start, 0, velocity, 0, i32::MAX, 0, i32::MAX, 0, 0)?;
                Ok(true)
            })?;
        }
        let span = {
            let mut state = self.state();
            let fling = state.input.fling.as_mut().expect("fling initialized");
            if fling.span.is_some() {
                return Ok(());
            }
            NativeStrictMode::enter_critical_span(Some("AbsListView-fling")).map(|span| {
                fling.span = Some(span);
            })
        };
        span.map_err(|error| {
            let _ = self.cancel_fling();
            native_handler_runtime::CallbackFailure::new(error)
        })
    }

    pub(super) unsafe fn begin_overfling(&self, velocity: i32) -> Result<()> {
        self.ensure_fling()?;
        let start = self.base.view().scroll()[1];
        let height = self.base.view().height();
        unsafe {
            self.start_fling_motion(start, TOUCH_MODE_OVERFLING, false, |scroller| {
                scroller.set_linear_interpolation(false);
                scroller.fling(0, start, 0, velocity, 0, 0, i32::MIN, i32::MAX, 0, height)?;
                Ok(true)
            })?;
        }
        self.base.view().invalidate()
    }

    pub(super) unsafe fn spring_back(&self) -> Result<()> {
        self.ensure_fling()?;
        let start = self.base.view().scroll()[1];
        let started = unsafe {
            self.start_fling_motion(start, TOUCH_MODE_OVERFLING, false,
                |scroller| Ok(scroller.spring_back(0, start, 0, 0, 0, 0)))?
        };
        if started {
            self.base.view().invalidate()
        } else {
            unsafe { self.end_touch_scroll() }
        }
    }

    pub(super) fn has_fling_runnable(&self) -> bool {
        self.state().input.fling.is_some()
    }

    pub(super) fn ensure_fling(&self) -> Result<()> {
        if self.has_fling_runnable() {
            return Ok(());
        }
        let context = self
            .base
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let scroller = unsafe { OverScroller::new(context.as_ref())? };
        self.state().input.fling.get_or_insert_with(|| Box::new(Fling {
            scroller,
            action: InputAction::new(self.same.clone(), Kind::Frame),
            generation: 0,
            motion: None,
            span: None,
        }));
        Ok(())
    }

    unsafe fn start_fling_motion(
        &self,
        start: i32,
        mode: i32,
        suppress_idle: bool,
        configure: impl FnOnce(&mut OverScroller) -> Result<bool>,
    ) -> Result<bool> {
        self.unschedule_fling(false)?;
        let (generation, action) = {
            let mut state = self.state();
            let fling = state.input.fling.as_mut().expect("fling initialized");
            match configure(&mut fling.scroller) {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(error) => {
                    fling.scroller.abort_animation();
                    let span = fling.span.take();
                    state.touch_mode = TOUCH_MODE_REST;
                    drop(state);
                    if let Some(span) = span {
                        span.finish();
                    }
                    return Err(error);
                }
            }
            fling.generation = fling.generation.wrapping_add(1);
            fling.motion = Some(Motion { last_y: start, suppress_idle });
            let frame = (fling.generation, fling.action.clone());
            state.touch_mode = mode;
            frame
        };
        unsafe { self.post_fling(generation, action)? };
        Ok(true)
    }

    unsafe fn post_fling(&self, generation: u64, action: Arc<InputAction>) -> Result<()> {
        let post = (|| unsafe {
            self.base
                .view()
                .reference()?
                .post_queued_on_animation(action)
        })();
        if post.is_err() && self.fling_is_current(generation) {
            self.state().touch_mode = TOUCH_MODE_REST;
            let _ = self.cancel_fling();
            let _ = self.report_scroll_state(IDLE);
        }
        post
    }

    pub(super) fn cancel_fling(&self) -> Result<()> {
        self.unschedule_fling(true)
    }

    fn unschedule_fling(&self, abort: bool) -> Result<()> {
        let (action, span) = match self.state().input.fling.as_mut() {
            Some(fling) => {
                let span = if abort {
                    fling.scroller.abort_animation();
                    fling.span.take()
                } else {
                    None
                };
                (fling.motion.take().map(|_| fling.action.clone()), span)
            }
            None => (None, None),
        };
        let remove = if let Some(action) = action {
            self.base
                .view()
                .reference()
                .and_then(|view| view.remove_queued_action(action.as_ref()))
                .map(|_| ())
        } else {
            Ok(())
        };
        let removed = remove.and(self.cancel_flywheel());
        if let Some(span) = span {
            span.finish();
        }
        removed
    }

    pub(super) unsafe fn check_flywheel(&self, action: Option<Arc<InputAction>>) -> Result<()> {
        let (pointer, tracker) = {
            let state = self.state();
            (state.input.active_pointer, state.input.tracker.clone())
        };
        let Some(tracker) = tracker.filter(|_| pointer != INVALID_POINTER) else {
            return Ok(());
        };
        tracker.compute_current_velocity(1000, self.maximum_velocity as f32);
        let velocity = -tracker.axis_velocity(1, pointer);
        let keep = velocity.abs() >= self.minimum_velocity as f32
            && self
                .state()
                .input
                .fling
                .as_ref()
                .is_some_and(|fling| {
                    fling.motion.is_some() && fling.scroller.is_scrolling_in_direction(0.0, velocity)
                });
        if keep {
            if let Some(action) = action {
                unsafe { self.post_input_action(action, 40)? };
            }
        } else {
            unsafe { self.end_touch_scroll()? };
            self.state().touch_mode = TOUCH_MODE_SCROLL;
            self.report_scroll_state(TOUCH_SCROLL)?;
        }
        Ok(())
    }

    pub(super) unsafe fn run_fling_frame(&self, action: &InputAction) -> Result<()> {
        let (generation, mode) = {
            let state = self.state();
            let mode = state.touch_mode;
            let Some(fling) = state.input.fling.as_ref() else {
                return Ok(());
            };
            if fling.motion.is_none()
                || !std::ptr::eq(fling.action.as_ref(), action)
                || (mode == TOUCH_MODE_SCROLL && fling.scroller.is_finished())
            {
                return Ok(());
            }
            (fling.generation, mode)
        };
        if !self.base.view().is_attached_to_window() {
            return unsafe { self.finish_fling_frame(generation) };
        }
        match mode {
            TOUCH_MODE_SCROLL | TOUCH_MODE_FLING => {
                // AOSP lays out changed data before sampling the OverScroller. Layout can
                // synchronously deliver OnScroll and replace the motion for this runnable.
                if self.base.state().data_changed {
                    if let Err(failure) = unsafe { self.layout_children() } {
                        let _ = unsafe { self.finish_fling_frame(generation) };
                        return Err(failure);
                    }
                    if !self.fling_is_current(generation) {
                        return Ok(());
                    }
                }
                if self.base.count() == 0 || self.base.group().child_count() == 0 {
                    self.bottom.on_release();
                    self.top.on_release();
                    return unsafe { self.finish_fling_frame(generation) };
                }
            }
            TOUCH_MODE_OVERFLING => {}
            _ => return unsafe { self.finish_fling_frame(generation) },
        }
        let update = {
            let mut state = self.state();
            let fling = state.input.fling.as_mut().expect("current fling");
            let motion = fling.motion.as_mut().expect("active fling motion");
            fling.scroller.compute_scroll_offset().map(|more| {
                let current = fling.scroller.current()[1];
                let delta = motion.last_y.wrapping_sub(current);
                motion.last_y = current;
                (more, current, delta, fling.scroller.current_velocity() as i32)
            })
        };
        let (more, current, delta, velocity) = match update {
            Ok(update) => update,
            Err(failure) => {
                let _ = unsafe { self.finish_fling_frame(generation) };
                return Err(failure);
            }
        };
        if !more {
            return unsafe { self.finish_fling_frame(generation) };
        }
        let frame = match mode {
            TOUCH_MODE_SCROLL | TOUCH_MODE_FLING => unsafe {
                self.scroll_fling_frame(generation, delta, velocity)
            },
            TOUCH_MODE_OVERFLING => unsafe { self.overfling_frame(generation, current, velocity) },
            _ => Ok(false),
        };
        match frame {
            Ok(true) => {
                let next = self.state().input.fling.as_ref()
                    .filter(|fling| fling.is_current(generation))
                    .map(|fling| fling.action.clone());
                if let Some(action) = next {
                    unsafe { self.post_fling(generation, action)? };
                }
                Ok(())
            }
            Ok(false) => unsafe { self.finish_fling_frame(generation) },
            Err(failure) => {
                let _ = unsafe { self.finish_fling_frame(generation) };
                Err(failure)
            }
        }
    }

    fn fling_is_current(&self, generation: u64) -> bool {
        self.state().input.fling.as_ref().is_some_and(|fling| fling.is_current(generation))
    }

    unsafe fn finish_fling_frame(&self, generation: u64) -> Result<()> {
        let (motion, span) = {
            let mut state = self.state();
            let Some(fling) = state.input.fling.as_mut().filter(|fling| fling.is_current(generation)) else {
                return Ok(());
            };
            fling.scroller.abort_animation();
            (fling.motion.take().expect("active fling motion"), fling.span.take())
        };
        let reset = unsafe { self.set_overscroll(0) };
        // An overscroll notification may have started a replacement.
        let same_fling = self.state().input.fling.as_ref()
            .is_some_and(|fling| fling.generation == generation);
        let finish = if same_fling {
            unsafe { self.finish_touch_scroll(!motion.suppress_idle) }
        } else {
            Ok(())
        };
        if let Some(span) = span {
            span.finish();
        }
        reset.and(finish)
    }

    unsafe fn scroll_fling_frame(
        &self,
        generation: u64,
        delta: i32,
        velocity: i32,
    ) -> Result<bool> {
        let count = self.base.group().child_count() as i32;
        let view = self.base.view();
        let [_, top, _, bottom] = view.padding();
        let viewport = view
            .height()
            .wrapping_sub(top)
            .wrapping_sub(bottom)
            .wrapping_sub(1)
            .max(0);
        let delta = self.consume_fling_stretch(delta).clamp(-viewport, viewport);
        let index = if delta > 0 { 0 } else { count - 1 };
        let row = self.required_child(index)?;
        let old_top = row.view().bounds()[1];
        let position = self.base.first_visible_position().wrapping_add(index);
        {
            let mut state = self.state();
            state.motion_position = position;
            state.motion_view_original_top = old_top;
        }
        let at_edge = unsafe { self.track_motion_scroll(delta, delta)? };
        if !at_edge || delta == 0 {
            return Ok(true);
        }
        if !self.fling_is_current(generation) {
            return Ok(false);
        }
        if !self.can_overscroll()? {
            self.stop_position_scroll()?;
            return Ok(false);
        }
        let overshoot = row.view().bounds()[1]
            .wrapping_sub(old_top)
            .wrapping_sub(delta);
        let offset = view.scroll()[1]
            .wrapping_add(overshoot)
            .clamp(-self.fling_distance, self.fling_distance);
        unsafe { self.set_overscroll(offset)? };
        {
            let mut state = self.state();
            let Some(fling) = state.input.fling.as_mut().filter(|fling| fling.is_current(generation)) else {
                return Ok(false);
            };
            fling
                .scroller
                .notify_vertical_edge_reached(offset, 0, self.fling_distance)?;
            state.touch_mode = TOUCH_MODE_OVERFLING;
        }
        if delta > 0 {
            self.top.on_absorb(velocity)
        } else {
            self.bottom.on_absorb(velocity)
        }
        view.invalidate()?;
        Ok(true)
    }

    unsafe fn overfling_frame(&self, generation: u64, current: i32, velocity: i32) -> Result<bool> {
        let old = self.base.view().scroll()[1];
        let next = current.clamp(-self.fling_distance, self.fling_distance);
        unsafe { self.set_overscroll(next)? };
        if current == next {
            return Ok(true);
        }
        if !self.fling_is_current(generation) {
            return Ok(false);
        }
        let velocity = if old <= 0 && current > 0 {
            velocity
        } else if old >= 0 && current < 0 {
            velocity.wrapping_neg()
        } else {
            unsafe { self.spring_back()? };
            return Ok(false);
        };
        {
            let mut state = self.state();
            let fling = state.input.fling.as_mut().expect("current overfling");
            fling.scroller.abort_animation();
        }
        unsafe { self.start_fling(velocity)? };
        Ok(false)
    }

    pub(super) fn displays_edges(&self) -> bool {
        self.base.view().over_scroll_mode() != 2
    }

    pub(super) fn can_overscroll(&self) -> Result<bool> {
        self.can_overscroll_in_mode(self.base.view().over_scroll_mode())
    }

    pub(super) fn can_overscroll_in_mode(&self, mode: i32) -> Result<bool> {
        match mode {
            0 => Ok(true),
            1 => {
                let count = self.base.group().child_count() as i32;
                if count != self.base.count() {
                    return Ok(true);
                }
                if count == 0 {
                    return Ok(false);
                }
                let [_, top, _, bottom] = self.state().list_padding;
                Ok(self.child_bounds(0)?[1] < top
                    || self.child_bounds(count - 1)?[3]
                        > self.base.view().height().wrapping_sub(bottom))
            }
            _ => Ok(false),
        }
    }

    pub(super) fn stop_stretch(&self, x: f32) -> bool {
        let displacement = x / self.base.view().width() as f32;
        let top = self.top.distance() != 0.0;
        let bottom = self.bottom.distance() != 0.0;
        if top {
            self.top.on_pull_distance(0.0, displacement);
        }
        if bottom {
            self.bottom.on_pull_distance(0.0, 1.0 - displacement);
        }
        top || bottom
    }

    pub(super) fn touch_stops_stretch(&self) -> Result<bool> {
        Ok((self.bottom.distance() != 0.0 && !self.can_scroll_down()?)
            || (self.top.distance() != 0.0 && !self.can_scroll_up()?))
    }

    pub(super) fn release_edges(&self) {
        if self.displays_edges() {
            self.top.on_release();
            self.bottom.on_release();
        }
    }

    pub(super) fn release_drag_glow(&self, delta: i32, x: f32) -> Result<i32> {
        let view = self.base.view();
        let height = view.height() as f32;
        let displacement = x / view.width() as f32;
        let consumed = if self.top.distance() != 0.0 {
            if self.can_scroll_up()? {
                self.top.on_release();
                0.0
            } else {
                self.top
                    .on_pull_distance(delta as f32 / height, displacement)
            }
        } else if self.bottom.distance() != 0.0 {
            if self.can_scroll_down()? {
                self.bottom.on_release();
                0.0
            } else {
                -self
                    .bottom
                    .on_pull_distance(delta.wrapping_neg() as f32 / height, 1.0 - displacement)
            }
        } else {
            return Ok(delta);
        };
        view.invalidate()?;
        Ok(delta.wrapping_sub((consumed * height + 0.5).floor() as i32))
    }

    pub(super) fn pull_edge(&self, delta: i32, x: f32) -> Result<()> {
        let view = self.base.view();
        let distance = delta as f32 / view.height() as f32;
        let displacement = x / view.width() as f32;
        if delta > 0 {
            self.top.on_pull_distance(distance, displacement);
            if !self.bottom.is_finished() {
                self.bottom.on_release();
            }
        } else {
            self.bottom.on_pull_distance(-distance, 1.0 - displacement);
            if !self.top.is_finished() {
                self.top.on_release();
            }
        }
        view.invalidate()
    }

    fn consume_fling_stretch(&self, delta: i32) -> i32 {
        const DESTRETCH_FACTOR: f32 = 4.0;
        let (edge, direction) = if delta < 0 && self.top.distance() != 0.0 {
            (&self.top, 1.0)
        } else if delta > 0 && self.bottom.distance() != 0.0 {
            (&self.bottom, -1.0)
        } else {
            return delta;
        };
        let height = self.base.view().height() as f32;
        let fraction = direction * delta as f32 * DESTRETCH_FACTOR / height;
        let used = ((direction * height / DESTRETCH_FACTOR) * edge.on_pull_distance(fraction, 0.5)
            + 0.5)
            .floor() as i32;
        if used != delta {
            edge.finish();
        }
        delta.wrapping_sub(used)
    }

    pub(super) unsafe fn set_overscroll(&self, y: i32) -> Result<()> {
        let view = self.base.view();
        let x = view.scroll()[0];
        unsafe { view.scroll_to(x, y) }
    }
}

impl Fling {
    fn is_current(&self, generation: u64) -> bool {
        self.generation == generation && self.motion.is_some()
    }
}

impl Drop for Fling {
    fn drop(&mut self) {
        if let Some(span) = self.span.take() {
            span.finish();
        }
    }
}
