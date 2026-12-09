// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's TaskViewTouchController for the original RecentsView cards.
use super::single_axis_swipe_detector::{Listener, SingleAxisSwipeDetector};
use crate::{launcher::Launcher, quickstep::{util::recents_oriented_state::Handler,
    views::recents_view::{DismissedCard, RecentsView}}, util::fling_block_check::FlingBlockCheck,
    views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_view_client::ViewMember;
use once_cell::unsync::OnceCell;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_CANCEL: i32 = 3;
const EDGE_NAV_BAR: i32 = 256;
const DISMISS_MIDPOINT: f32 = 0.5;

#[derive(Clone)]
struct TaskDrag {
    card: DismissedCard,
    end_displacement: f32,
}

pub(crate) struct LauncherTaskViewController {
    activity: Weak<Launcher>,
    same: Weak<Self>,
    recents_view: RefCell<Option<ViewMember>>,
    detector: OnceCell<SingleAxisSwipeDetector>,
    is_rtl: Cell<bool>,
    no_intercept: Cell<bool>,
    cancelled: Cell<bool>,
    dragging: Cell<bool>,
    settling: Cell<bool>,
    progress: Cell<f32>,
    displacement_shift: Cell<f32>,
    override_velocity: Cell<Option<f32>>,
    previously_going_up: Cell<bool>,
    fling_block: FlingBlockCheck,
    task: RefCell<Option<TaskDrag>>,
}

impl LauncherTaskViewController {
    pub fn new(activity: &Rc<Launcher>) -> Result<Rc<Self>> {
        let this = Rc::new_cyclic(|same| Self {
            activity: Rc::downgrade(activity), same: same.clone(), recents_view: RefCell::new(None),
            detector: OnceCell::new(), is_rtl: Cell::new(false), no_intercept: Cell::new(false),
            cancelled: Cell::new(false), dragging: Cell::new(false), settling: Cell::new(false),
            progress: Cell::new(0.0), previously_going_up: Cell::new(true),
            displacement_shift: Cell::new(0.0), override_velocity: Cell::new(None),
            fling_block: FlingBlockCheck::default(), task: RefCell::new(None),
        });
        let recents = activity.overview_panel_member();
        this.recents_view.replace(recents.clone());
        this.is_rtl.set(crate::utilities::Utilities::is_rtl(&activity.resources()?)?);
        let recents = recents.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let direction = Launcher::overview_up_down_swipe_direction_of(recents)?;
        let listener: Rc<dyn Listener> = this.clone();
        let detector = SingleAxisSwipeDetector::new(activity, Rc::downgrade(&listener), direction)?;
        this.detector.set(detector).unwrap_or_else(|_| unreachable!("original final detector"));
        Ok(this)
    }

    fn detector(&self) -> Result<&SingleAxisSwipeDetector> {
        self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn with_recents<T>(&self,
        action: impl FnOnce(&RecentsView, &native_view_client::View) -> Result<T>) -> Result<T> {
        let member = self.recents_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        RecentsView::with_view(&member.rooted()?, action)
    }

    fn clear_touch_state(&self) -> Result<()> {
        let detector = self.detector()?;
        detector.finished_scrolling()?;
        detector.set_detectable_scroll_conditions(0, false);
        self.task.borrow_mut().take();
        self.dragging.set(false);
        self.settling.set(false);
        self.cancelled.set(false);
        self.progress.set(0.0);
        self.displacement_shift.set(0.0);
        self.override_velocity.set(None);
        Ok(())
    }

    fn drag_velocity(&self, task: &TaskDrag, resource: u32) -> Result<Option<f32>> {
        let Some(resources) = self.with_recents(|recents, view| recents.drag_resources(view, &task.card))?
            else { return Ok(None); };
        Ok(Some(resources.dimension_float(resource)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?))
    }

    fn retire_stale_drag(&self, task: &TaskDrag) -> Result<()> {
        unsafe { self.with_recents(|recents, view| recents.abandon_task_drag(view, &task.card))?; }
        self.clear_touch_state()
    }

    unsafe fn select_task(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        if event.edge_flags()? & EDGE_NAV_BAR != 0 { return Ok(false); }
        let activity = self.activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        use crate::launcher_state::LauncherState::{Overview, OverviewModalTask};
        let accessible = crate::abstract_floating_view::TYPE_ALL & !(1 << 6) & !(1 << 8) & !(1 << 9);
        if activity.top_open_floating_view(accessible)?.is_some()
            || !activity.is_in_state(Overview)? || activity.is_in_state(OverviewModalTask)? { return Ok(false); }
        let point = [event.raw_x()?, event.raw_y()?];
        self.with_recents(|recents, view| {
            let Some((card, distance)) = recents.dismiss_hit(view, point)? else { return Ok(false); };
            let direction = match recents.get_paged_orientation_handler() {
                Handler::Portrait => 1,
                Handler::Landscape if self.is_rtl.get() => 2,
                Handler::Seascape if !self.is_rtl.get() => 2,
                _ => 1,
            };
            let sign = match recents.get_paged_orientation_handler() {
                Handler::Portrait => -1.0,
                Handler::Landscape if !self.is_rtl.get() => 1.0,
                Handler::Seascape if self.is_rtl.get() => 1.0,
                _ => -1.0,
            };
            self.task.replace(Some(TaskDrag { card, end_displacement: sign * distance }));
            self.detector()?.set_detectable_scroll_conditions(direction, false);
            Ok(true)
        })
    }
}

impl Listener for LauncherTaskViewController {
    fn on_drag_start(&self, start: bool, _displacement: f32) -> Result<()> {
        let task = self.task.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let progress = unsafe { self.with_recents(|recents, view| recents.begin_task_drag(view, &task.card, !start))? };
        let Some(progress) = progress else { return self.clear_touch_state(); };
        self.dragging.set(true);
        self.settling.set(false);
        self.progress.set(progress);
        self.displacement_shift.set(2.0 * progress * task.end_displacement);
        self.override_velocity.set(None);
        self.previously_going_up.set(true);
        self.fling_block.unblock_fling();
        Ok(())
    }

    fn on_drag(&self, displacement: f32, _orthogonal: f32, _event: BorrowedMotionEvent<'_>) -> Result<bool> {
        let Some(task) = self.task.borrow().clone() else { return Ok(false); };
        if task.end_displacement == 0.0 { return Ok(false); }
        let travel = (displacement + self.displacement_shift.get()) / task.end_displacement;
        let going_up = travel >= 0.0;
        if self.previously_going_up.replace(going_up) != going_up { self.fling_block.block_fling(); }
        else { self.fling_block.on_event(); }
        if going_up && self.progress.get() >= DISMISS_MIDPOINT {
            let Some(velocity) = self.drag_velocity(&task, crate::r::DEFAULT_TASK_DISMISS_DRAG_VELOCITY)? else {
                self.retire_stale_drag(&task)?;
                self.detector()?.release_pointer()?;
                return Ok(false);
            };
            self.override_velocity.set(Some(velocity.copysign(task.end_displacement)));
            self.detector()?.end_drag()?;
            return Ok(true);
        }
        let fraction = (travel * DISMISS_MIDPOINT).clamp(0.0, 1.0);
        let moved = self.with_recents(|recents, view| recents.set_drag_progress(view, &task.card, fraction))?;
        if !moved {
            self.retire_stale_drag(&task)?;
            self.detector()?.release_pointer()?;
            return Ok(false);
        }
        self.progress.set(fraction);
        Ok(true)
    }

    fn on_drag_end(&self, velocity: f32) -> Result<()> {
        let Some(task) = self.task.borrow().clone() else { return self.clear_touch_state(); };
        let Some(max_velocity) = self.drag_velocity(&task, crate::r::MAX_TASK_DISMISS_DRAG_VELOCITY)? else {
            return self.retire_stale_drag(&task);
        };
        let velocity = self.override_velocity.take().unwrap_or(velocity).clamp(-max_velocity, max_velocity);
        let progress = self.progress.get();
        let fling = self.detector()?.inherited.is_fling(velocity);
        let blocked_fling = fling && self.fling_block.is_blocked();
        let complete = !self.cancelled.get() && if fling && !blocked_fling { velocity * task.end_displacement > 0.0 }
            else { progress > 0.5 };
        // Original BaseSwipeDetector duration and TaskViewTouchController bounds.
        let remaining = if complete { 1.0 - progress } else { progress };
        let mut duration = (1200.0 / (0.5 * velocity).abs().max(2.0) * remaining.max(0.2)).max(100.0) as i64;
        if blocked_fling && !complete {
            duration *= (velocity.abs() / 2.0).clamp(2.0, 6.0) as i64;
        }
        self.settling.set(true);
        self.dragging.set(false);
        let same = self.same.clone();
        let result = unsafe { self.with_recents(|recents, view| recents.dismiss_dragged_task(view,
            &task.card, complete, duration.clamp(300, 600), Box::new(move || {
                if let Some(controller) = same.upgrade() { controller.clear_touch_state()?; }
                Ok(())
            }))) };
        if result.is_err() { self.retire_stale_drag(&task)?; }
        result
    }
}

impl TouchController for LauncherTaskViewController {
    fn on_controller_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        if event.action()? == ACTION_CANCEL { self.cancelled.set(true); }
        self.detector()?.on_touch_event(event)
    }

    fn on_controller_intercept_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        let action = event.action()?;
        if matches!(action, ACTION_UP | ACTION_CANCEL) && !self.dragging.get() && !self.settling.get() {
            self.clear_touch_state()?;
        }
        if action == ACTION_DOWN {
            if self.settling.get() {
                if event.edge_flags()? & EDGE_NAV_BAR != 0 { return Ok(false); }
                self.no_intercept.set(false);
                self.detector()?.set_detectable_scroll_conditions(3, true);
            } else {
                self.task.borrow_mut().take();
                self.no_intercept.set(!unsafe { self.select_task(event)? });
            }
        }
        if self.no_intercept.get() { return Ok(false); }
        self.on_controller_touch_event(event)?;
        Ok(self.detector()?.is_dragging_or_settling())
    }
}
