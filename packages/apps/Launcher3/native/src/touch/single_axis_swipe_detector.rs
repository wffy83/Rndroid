// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SingleAxisSwipeDetector constructor. Its listener is the SAME
//! enclosing APP controller; no gesture or listener notification is fabricated.
use super::base_swipe_detector::{BaseSwipeDetector, Callbacks};
use crate::launcher::Launcher;
use native_motion_event_client::BorrowedMotionEvent;
use native_handler_runtime::CallbackFailure;
use std::{cell::Cell, rc::{Rc, Weak}};

/// The original two static Direction instances' finite same-image identity.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction { Vertical, Horizontal }
pub(crate) trait Listener {
    fn on_drag_start(&self, start: bool, displacement: f32) -> Result<(), CallbackFailure>;
    fn on_drag(&self, displacement: f32, orthogonal: f32, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure>;
    fn on_drag_end(&self, velocity: f32) -> Result<(), CallbackFailure>;
}
pub(crate) struct SingleAxisSwipeDetector {
    pub(super) inherited: BaseSwipeDetector,
    direction: Direction,
    listener: Weak<dyn Listener>,
    scroll_directions: Cell<i32>,
    touch_slop_multiplier: Cell<f32>,
}
impl SingleAxisSwipeDetector {
    /// Retains the original constructor Context and the selected inward listener.
    pub fn new(activity: &Rc<Launcher>, listener: Weak<dyn Listener>, direction: Direction)
        -> Result<Self, CallbackFailure> {
        let context = activity.base.constructor_context()?;
        let configuration = native_view_configuration_client::ViewConfiguration::get(&context)?;
        let is_rtl = crate::utilities::Utilities::is_rtl(&activity.resources()?)?;
        let inherited = BaseSwipeDetector::new(activity, &configuration, is_rtl)?;
        Ok(Self { inherited, direction, listener,
            scroll_directions: Cell::new(0), touch_slop_multiplier: Cell::new(1.) })
    }
}

impl SingleAxisSwipeDetector {
    pub fn set_detectable_scroll_conditions(&self, flags: i32, ignore_slop: bool) {
        self.scroll_directions.set(flags);
        self.inherited.set_ignore_slop_when_settling(ignore_slop);
    }
    pub(super) fn set_touch_slop_multiplier(&self, multiplier: f32) {
        self.touch_slop_multiplier.set(multiplier);
    }
    pub fn finished_scrolling(&self) -> Result<(), CallbackFailure> { self.inherited.finished_scrolling(self) }
    pub(super) fn end_drag(&self) -> Result<(), CallbackFailure> { self.inherited.end_drag(self) }
    pub(super) fn release_pointer(&self) -> Result<(), CallbackFailure> { self.inherited.release_pointer() }
    pub fn is_dragging_or_settling(&self) -> bool { self.inherited.is_dragging_or_settling() }
    pub fn on_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        self.inherited.on_touch_event(event, self)
    }
    fn listener(&self) -> Result<Rc<dyn Listener>, CallbackFailure> {
        self.listener.upgrade().ok_or_else(|| crate::boundary("SwipeDetector lost its original listener owner"))
    }
    fn primary(&self, value: [f32; 2]) -> f32 { match self.direction { Direction::Vertical => value[1], Direction::Horizontal => value[0] } }
    fn orthogonal(&self, value: [f32; 2]) -> f32 { match self.direction { Direction::Vertical => value[0], Direction::Horizontal => value[1] } }
}
impl Callbacks for SingleAxisSwipeDetector {
    fn should_scroll_start(&self, displacement: [f32; 2]) -> bool {
        let slop = self.inherited.touch_slop * self.touch_slop_multiplier.get();
        let orthogonal = self.orthogonal(displacement).abs();
        // Java Math.max propagates NaN; Rust f32::max instead selects its other operand.
        let minimum = if slop.is_nan() || orthogonal.is_nan() { f32::NAN } else { slop.max(orthogonal) };
        let primary = self.primary(displacement);
        if primary.abs() < minimum { return false; }
        let (positive, negative) = match self.direction {
            Direction::Vertical => (primary < 0.0, primary > 0.0),
            Direction::Horizontal => (primary > 0.0, primary < 0.0),
        };
        self.scroll_directions.get() & 2 != 0 && negative || self.scroll_directions.get() & 1 != 0 && positive
    }
    fn drag_start(&self, recatch: bool, subtract: [f32; 2]) -> Result<(), CallbackFailure> {
        self.listener()?.on_drag_start(!recatch, self.primary(subtract))
    }
    fn dragging(&self, displacement: [f32; 2], event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        self.listener()?.on_drag(self.primary(displacement), self.orthogonal(displacement), event).map(|_| ())
    }
    fn drag_end(&self, velocity: [f32; 2]) -> Result<(), CallbackFailure> {
        self.listener()?.on_drag_end(self.primary(velocity))
    }
}
