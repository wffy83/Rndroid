// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseSwipeDetector state transitions and pointer/velocity lifetime.
//! The private reentrant Runnable queue is represented by state commands on the
//! same detector; no queue value escapes or captures its owner in a strong cycle.
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use native_view_configuration_client::ViewConfiguration;
use native_motion_event_client::BorrowedMotionEvent;
use native_velocity_tracker_client::VelocityTracker;
use std::{cell::{Cell, RefCell}, collections::VecDeque, rc::{Rc, Weak}};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScrollState { Idle, Dragging, Settling }
pub(super) struct BaseSwipeDetector {
    pub touch_slop: f32,
    pub max_velocity: f32,
    pub is_rtl: bool,
    release_velocity: f32,
    down_pos: Cell<[f32; 2]>,
    last_pos: Cell<[f32; 2]>,
    set_state_queue: RefCell<VecDeque<ScrollState>>,
    active_pointer_id: Cell<i32>,
    velocity_tracker: RefCell<Option<VelocityTracker>>,
    last_displacement: Cell<[f32; 2]>,
    displacement: Cell<[f32; 2]>,
    subtract_displacement: Cell<[f32; 2]>,
    state: Cell<ScrollState>,
    is_setting_state: Cell<bool>,
    ignore_slop_when_settling: Cell<bool>,
    // All selected callers pass that SAME Launcher, not a themed Context or
    // Application. This is its inward field edge; the containing controller's
    // original Activity/View source covers synchronous and escaping use.
    _context: Weak<Launcher>,
}
impl BaseSwipeDetector {
    /// Called only after the original superclass arguments have been evaluated:
    /// ViewConfiguration.get(context), then isRtl(context.getResources()).
    pub fn new(activity: &Rc<Launcher>, configuration: &ViewConfiguration,
        is_rtl: bool) -> Result<Self, CallbackFailure> {
        let touch_slop = configuration.scaled_touch_slop()? as f32;
        let max_velocity = configuration.scaled_maximum_fling_velocity()? as f32;
        let release_velocity = activity.resources()?.dimension(
            crate::r::BASE_SWIFT_DETECTOR_FLING_RELEASE_VELOCITY).map_err(|error|error.into_callback_failure())? as f32;
        Ok(Self { touch_slop, max_velocity, is_rtl, release_velocity,
            down_pos: Cell::new([0.; 2]), last_pos: Cell::new([0.; 2]),
            set_state_queue: RefCell::new(VecDeque::new()), active_pointer_id: Cell::new(-1),
            velocity_tracker: RefCell::new(None), last_displacement: Cell::new([0.; 2]),
            displacement: Cell::new([0.; 2]), subtract_displacement: Cell::new([0.; 2]),
            state: Cell::new(ScrollState::Idle), is_setting_state: Cell::new(false),
            ignore_slop_when_settling: Cell::new(false), _context: Rc::downgrade(activity) })
    }
    pub fn is_dragging_or_settling(&self) -> bool { self.state.get() != ScrollState::Idle }
    pub fn is_fling(&self, velocity: f32) -> bool { velocity.abs() > self.release_velocity }
}

// The four original abstract superclass callbacks, within this APP only.
pub(super) trait Callbacks {
    fn should_scroll_start(&self, displacement: [f32; 2]) -> bool;
    fn drag_start(&self, recatch: bool, subtract: [f32; 2]) -> Result<(), CallbackFailure>;
    fn dragging(&self, displacement: [f32; 2], event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure>;
    fn drag_end(&self, velocity: [f32; 2]) -> Result<(), CallbackFailure>;
}
impl BaseSwipeDetector {
    pub fn is_idle(&self) -> bool { self.state.get() == ScrollState::Idle }
    pub fn set_ignore_slop_when_settling(&self, ignore: bool) { self.ignore_slop_when_settling.set(ignore); }
    pub fn finished_scrolling(&self, callbacks: &dyn Callbacks) -> Result<(), CallbackFailure> {
        self.set_state(ScrollState::Idle, callbacks)
    }
    fn tracker(&self) -> Result<VelocityTracker, CallbackFailure> {
        self.velocity_tracker.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn on_touch_event(&self, event: BorrowedMotionEvent<'_>, callbacks: &dyn Callbacks)
        -> Result<bool, CallbackFailure> {
        let action = event.action_masked()?;
        if action == 0 {
            let tracker = self.velocity_tracker.borrow().clone();
            if let Some(tracker) = tracker { tracker.clear()?; }
        }
        if self.velocity_tracker.borrow().is_none() {
            let tracker = VelocityTracker::obtain()?;
            let old = self.velocity_tracker.replace(Some(tracker)); drop(old);
        }
        self.tracker()?.add_movement(Some(event))?;
        match action {
            0 => {
                self.active_pointer_id.set(event.pointer_id(0)?);
                self.down_pos.set([event.x(0)?, event.y(0)?]);
                self.last_pos.set(self.down_pos.get());
                self.last_displacement.set([0.0; 2]); self.displacement.set([0.0; 2]);
                if self.state.get() == ScrollState::Settling && self.ignore_slop_when_settling.get() {
                    self.set_state(ScrollState::Dragging, callbacks)?;
                }
            }
            6 => {
                let index = event.action_index()?;
                if event.pointer_id(index)? == self.active_pointer_id.get() {
                    let next = if index == 0 { 1 } else { 0 };
                    let last = self.last_pos.get(); let down = self.down_pos.get();
                    self.down_pos.set([event.x(next)? - (last[0] - down[0]),
                        event.y(next)? - (last[1] - down[1])]);
                    self.last_pos.set([event.x(next)?, event.y(next)?]);
                    self.active_pointer_id.set(event.pointer_id(next)?);
                }
            }
            2 => {
                let index = event.find_pointer_index(self.active_pointer_id.get())?;
                if index != -1 {
                    let down = self.down_pos.get();
                    let mut displacement = [event.x(index)? - down[0], event.y(index)? - down[1]];
                    if self.is_rtl { displacement[0] = -displacement[0]; }
                    self.displacement.set(displacement);
                    if self.state.get() != ScrollState::Dragging && callbacks.should_scroll_start(displacement) {
                        self.set_state(ScrollState::Dragging, callbacks)?;
                    }
                    if self.state.get() == ScrollState::Dragging {
                        // Original compares two distinct PointF references, not their values.
                        // SingleAxis consumes the shared temporary's scalar components before
                        // invoking its listener; no PointF alias escapes this internal boundary.
                        let displacement = self.displacement.get();
                        self.last_displacement.set(displacement);
                        let subtract = self.subtract_displacement.get();
                        callbacks.dragging([displacement[0] - subtract[0], displacement[1] - subtract[1]], event)?;
                    }
                    self.last_pos.set([event.x(index)?, event.y(index)?]);
                }
            }
            1 | 3 => self.end_drag(callbacks)?,
            _ => {}
        }
        Ok(true)
    }

    pub(super) fn end_drag(&self, callbacks: &dyn Callbacks) -> Result<(), CallbackFailure> {
        if self.state.get() == ScrollState::Dragging {
            self.set_state(ScrollState::Settling, callbacks)?;
        }
        self.release_pointer()
    }

    pub(super) fn release_pointer(&self) -> Result<(), CallbackFailure> {
        self.active_pointer_id.set(-1);
        if let Some(tracker) = self.velocity_tracker.take() { tracker.recycle()?; }
        Ok(())
    }
    fn set_state(&self, next: ScrollState, callbacks: &dyn Callbacks) -> Result<(), CallbackFailure> {
        if self.is_setting_state.get() {
            let mut queue = self.set_state_queue.borrow_mut();
            queue.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            queue.push_back(next); return Ok(());
        }
        self.is_setting_state.set(true);
        if next == ScrollState::Dragging {
            let subtract = if self.state.get() == ScrollState::Settling && self.ignore_slop_when_settling.get() {
                [0.0; 2]
            } else {
                self.displacement.get().map(|value| if value > 0.0 { self.touch_slop } else { -self.touch_slop })
            };
            self.subtract_displacement.set(subtract);
            match self.state.get() {
                ScrollState::Idle => callbacks.drag_start(false, subtract)?,
                ScrollState::Settling => callbacks.drag_start(true, subtract)?,
                ScrollState::Dragging => {}
            }
        }
        if next == ScrollState::Settling {
            self.tracker()?.compute_current_velocity(1000, self.max_velocity)?;
            let mut velocity = [self.tracker()?.x_velocity(-1)? / 1000.0,
                self.tracker()?.y_velocity(-1)? / 1000.0];
            if self.is_rtl { velocity[0] = -velocity[0]; }
            callbacks.drag_end(velocity)?;
        }
        // Not a finally: callback errors retain the original setting flag and
        // queued suffix. Reentrant commands run only after normal publication.
        self.state.set(next); self.is_setting_state.set(false);
        let queued = self.set_state_queue.borrow_mut().pop_front();
        if let Some(queued) = queued { self.set_state(queued, callbacks)?; }
        Ok(())
    }
}
