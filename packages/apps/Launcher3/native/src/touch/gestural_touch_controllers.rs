// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's three Launcher-side touch controllers for the gestural navigation mode.
use super::abstract_state_change_touch_controller::{AbstractStateChangeFields, CancelState};
use super::base_swipe_detector::{BaseSwipeDetector, Callbacks};
use super::portrait_states_touch_controller::PortraitStatesTouchController;
use super::single_axis_swipe_detector::{Direction, Listener, SingleAxisSwipeDetector};
use crate::anim::pending_animation::{add_value_events, add_value_update, AnimationEvents};
use crate::launcher::Launcher;
use crate::launcher_state::LauncherState::{self, AllApps, Hint, Normal, Overview, QuickSwitchFromHome};
use crate::statemanager::state_manager::WorkspacePlayback;
use crate::views::base_drag_layer::TouchController;
use native_handler_runtime::{CallbackFailure, CallbackToken, RunnableAction};
use native_motion_event_client::BorrowedMotionEvent;
use native_throwable_sdk::null_pointer_failure;
use native_value_animator_client::ValueAnimator;
use native_velocity_tracker_client::VelocityTracker;
use native_view_configuration_client::ViewConfiguration;
use once_cell::unsync::OnceCell;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

const NAV_BAR_EDGE: i32 = 1 << 8;
const OVERVIEW_DISABLED: i32 = 1 << 7;
const ONE_HANDED_ACTIVE: i32 = 1 << 16;
const FORCE_PAUSE_TIMEOUT_MS: i64 = 300;

fn launcher(owner: &Weak<Launcher>) -> Result<Rc<Launcher>> {
    owner.upgrade().ok_or_else(null_pointer_failure)
}

fn system_ui_flags(launcher: &Launcher) -> Result<i32> {
    Ok(launcher.class_statics().system_ui_proxy(launcher.application_context())?
        .last_system_ui_state_flags())
}

fn dimension(launcher: &Launcher, name: &str) -> Result<f32> {
    let resources = launcher.resources()?;
    let id = resources.named_identifier(name, "dimen", "com.android.launcher3")
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    resources.dimension_float(id)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
}

struct PauseListener {
    launcher: Weak<Launcher>,
    token: CallbackToken,
    tracker: VelocityTracker,
    previous: Cell<Option<f32>>,
    paused: Cell<bool>,
    ever_paused: Cell<bool>,
    blocked: Cell<bool>,
    very_slow: f32,
    somewhat_fast: f32,
    fast: f32,
    on_pause: Box<dyn Fn() -> Result>,
}

impl PauseListener {
    fn new(launcher: &Rc<Launcher>, on_pause: impl Fn() -> Result + 'static) -> Result<Rc<Self>> {
        Ok(Rc::new(Self {
            launcher: Rc::downgrade(launcher), token: CallbackToken::new(),
            tracker: VelocityTracker::obtain()?, previous: Cell::new(None), paused: Cell::new(false),
            ever_paused: Cell::new(false), blocked: Cell::new(true),
            very_slow: dimension(launcher, "motion_pause_detector_speed_very_slow")?,
            somewhat_fast: dimension(launcher, "motion_pause_detector_speed_somewhat_fast")?,
            fast: dimension(launcher, "motion_pause_detector_speed_fast")?,
            on_pause: Box::new(on_pause),
        }))
    }

    fn clear(&self) -> Result {
        if let Some(launcher) = self.launcher.upgrade() {
            launcher.handler.remove_callbacks(self.token, None);
        }
        self.blocked.set(true);
        self.previous.set(None);
        self.paused.set(false);
        self.ever_paused.set(false);
        self.tracker.clear()
    }

    fn update_paused(&self, pause: bool) -> Result {
        let next = pause && !self.blocked.get();
        if next && !self.paused.replace(next) && !self.ever_paused.replace(true) {
            (self.on_pause)()?;
        } else {
            self.paused.set(next);
        }
        Ok(())
    }

    unsafe fn add_position(self: &Rc<Self>, event: BorrowedMotionEvent<'_>, blocked: bool) -> Result {
        let launcher = launcher(&self.launcher)?;
        self.blocked.set(blocked);
        self.tracker.add_movement(Some(event))?;
        self.tracker.compute_current_velocity(1, f32::MAX)?;
        let velocity = self.tracker.y_velocity(-1)?;
        if let Some(previous) = self.previous.replace(Some(velocity)) {
            let speed = velocity.abs();
            let previous_speed = previous.abs();
            let pause = if self.paused.get() {
                speed < self.fast || previous_speed < self.fast
            } else if velocity.is_sign_negative() != previous.is_sign_negative() {
                false
            } else {
                speed < self.very_slow && previous_speed < self.very_slow
                    || !self.ever_paused.get() && speed < previous_speed * 0.6 && speed < self.somewhat_fast
            };
            self.update_paused(pause)?;
        } else if blocked {
            self.update_paused(false)?;
        }
        launcher.handler.remove_callbacks(self.token, None);
        let source = launcher.activity_source()?.rooted_shared()?;
        let callback = Rc::new(PauseTimeout(Rc::downgrade(self)));
        launcher.handler.post_delayed_local(callback, self.token, FORCE_PAUSE_TIMEOUT_MS, &source)?;
        Ok(())
    }
}

struct PauseTimeout(Weak<PauseListener>);

impl RunnableAction for PauseTimeout {
    fn run(&self) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |owner| owner.update_paused(true))
    }
}

pub(crate) struct NoButtonNavbarToOverviewTouchController {
    same: Weak<Self>,
    portrait: AbstractStateChangeFields,
    pause: OnceCell<Rc<PauseListener>>,
    starts_from_nav_bar: Cell<bool>,
    started_overview: Cell<bool>,
    reached_overview: Cell<bool>,
    end_drag: Cell<bool>,
    canceled: Cell<bool>,
    origin: Cell<[f32; 2]>,
    start_y: Cell<f32>,
    min_displacement: f32,
}

impl NoButtonNavbarToOverviewTouchController {
    pub(crate) unsafe fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>> {
        let configuration = ViewConfiguration::get(&launcher.base.constructor_context()?)?;
        let slop = configuration.scaled_touch_slop()? as f32;
        let controller = Rc::new_cyclic(|same: &Weak<Self>| {
            let cancel: Weak<dyn CancelState> = same.clone();
            Self {
                same: same.clone(), portrait: AbstractStateChangeFields::zeroed(cancel), pause: OnceCell::new(),
                starts_from_nav_bar: Cell::new(false), started_overview: Cell::new(false),
                reached_overview: Cell::new(false), end_drag: Cell::new(false), canceled: Cell::new(false),
                origin: Cell::new([0.0; 2]), start_y: Cell::new(0.0), min_displacement: slop,
            }
        });
        let listener: Rc<dyn Listener> = controller.clone();
        controller.portrait.initialize(launcher, Rc::downgrade(&listener), Direction::Vertical)?;
        let weak = controller.same.clone();
        let pause = PauseListener::new(launcher, move || weak.upgrade().map_or(Ok(()), |owner|
            unsafe { owner.on_motion_pause_detected() }))?;
        controller.pause.set(pause).unwrap_or_else(|_| unreachable!());
        Ok(controller)
    }

    fn pause(&self) -> &Rc<PauseListener> { self.pause.get().expect("motion pause detector assigned") }

    fn target(&self, from: LauncherState, positive: bool) -> Result<LauncherState> {
        if from == Normal && self.starts_from_nav_bar.get() {
            Ok(if positive { Hint } else { Normal })
        } else {
            PortraitStatesTouchController::target_state(from, positive)
        }
    }

    unsafe fn on_motion_pause_detected(&self) -> Result {
        if !self.portrait.has_animation() || self.started_overview.replace(true) { return Ok(()); }
        let launcher = self.portrait.launcher()?;
        let weak = self.same.clone();
        unsafe { launcher.state_manager()?.go_to_state_with_animation(Overview, true, Some(Box::new(move |success| {
            if let Some(owner) = weak.upgrade() {
                owner.reached_overview.set(success);
                if success && owner.end_drag.get() {
                    owner.complete_overview_drag()?;
                }
            }
            Ok(())
        }))) }
    }

    fn complete_overview_drag(&self) -> Result {
        let launcher = self.portrait.launcher()?;
        let panel = launcher.overview_panel()?;
        let view = panel.view();
        let from = [view.translation_x()?, view.translation_y()?];
        if from == [0.0; 2] {
            return self.clear_state();
        }
        let density = launcher.resources()?.display_metrics()?.density();
        let duration = (from[0].abs().max(from[1].abs()) / density / 0.8).max(100.0) as i64;
        let player = ValueAnimator::of_float_pair(0.0, 1.0)?;
        player.set_duration(duration)?;
        let projection = panel.downgrade()?;
        add_value_update(&player, move |animator| {
            let remaining = 1.0 - animator.animated_value()?;
            let root = projection.rooted()?;
            root.view().set_translation_x(from[0] * remaining)?;
            root.view().set_translation_y(from[1] * remaining)
        })?;
        let weak = self.same.clone();
        add_value_events(&player, AnimationEvents::new(|| Ok(()), move |_| {
            weak.upgrade().map_or(Ok(()), |owner| owner.clear_state())
        }))?;
        let source = launcher.activity_source()?.rooted()?;
        player.start(&source, launcher.application_context().source_binding())
    }
}

impl CancelState for NoButtonNavbarToOverviewTouchController {
    fn clear_state(&self) -> Result {
        self.started_overview.set(false);
        self.reached_overview.set(false);
        self.end_drag.set(false);
        self.pause().clear()?;
        self.portrait.clear_gesture()
    }
}

impl Listener for NoButtonNavbarToOverviewTouchController {
    fn on_drag_start(&self, _start: bool, displacement: f32) -> Result {
        self.pause().clear()?;
        self.end_drag.set(false);
        self.reached_overview.set(false);
        self.started_overview.set(false);
        self.canceled.set(false);
        let weak = self.same.clone();
        unsafe {
            self.portrait.begin_vertical_swipe(displacement, |from, positive| self.target(from, positive), move || {
                if let Some(owner) = weak.upgrade() {
                    if !owner.started_overview.get() { return owner.clear_state(); }
                }
                Ok(())
            })
        }
    }

    fn on_drag(&self, y: f32, x: f32, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        let launcher = self.portrait.launcher()?;
        unsafe {
            if self.started_overview.get() && !self.reached_overview.get() {
                self.origin.set([x, y]);
                self.start_y.set(event.y(0)?);
            } else if self.reached_overview.get() {
                let panel = launcher.overview_panel()?;
                let [x0, y0] = self.origin.get();
                panel.view().set_translation_x((x - x0) * 0.25)?;
                let delta_y = y - y0;
                let limit = self.start_y.get().max(1.0);
                panel.view().set_translation_y(delta_y / (1.0 + delta_y.abs() / limit) * 0.25)?;
            }
            let can_pause = self.starts_from_nav_bar.get() && self.portrait.start_state() == Some(Normal)
                && system_ui_flags(&launcher)? & OVERVIEW_DISABLED == 0;
            if can_pause {
                self.pause().add_position(event, -y < self.min_displacement)?;
            }
        }
        if self.started_overview.get() { Ok(true) } else { self.portrait.update_vertical_swipe(y) }
    }

    fn on_drag_end(&self, velocity: f32) -> Result {
        let paused = self.pause().paused.get();
        self.pause().clear()?;
        if !self.started_overview.get() {
            return unsafe { self.portrait.end_vertical_swipe(velocity) };
        }
        self.end_drag.set(true);
        unsafe {
            if self.canceled.get() || !paused {
                let launcher = self.portrait.launcher()?;
                let panel = launcher.overview_panel()?;
                panel.view().set_translation_x(0.0)?;
                panel.view().set_translation_y(0.0)?;
                launcher.state_manager()?.go_to_state_with_animation(Normal, true, None)?;
                self.clear_state()
            } else if self.reached_overview.get() {
                self.complete_overview_drag()
            } else {
                Ok(())
            }
        }
    }
}

impl TouchController for NoButtonNavbarToOverviewTouchController {
    fn on_controller_intercept_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        unsafe {
            self.portrait.intercept(event, || {
                self.starts_from_nav_bar.set(event.edge_flags()? & NAV_BAR_EDGE != 0);
                let launcher = self.portrait.launcher()?;
                let multiplier = if system_ui_flags(&launcher)? & ONE_HANDED_ACTIVE != 0 { 2.5 } else { 1.0 };
                self.portrait.detector().set_touch_slop_multiplier(multiplier);
                Ok(!launcher.is_in_state(Hint)? && PortraitStatesTouchController::can_intercept_portrait(&self.portrait, event)?)
            }, |from, positive| self.target(from, positive))
        }
    }

    fn on_controller_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        self.canceled.set(event.action_masked()? == 3);
        self.portrait.on_touch(event)
    }
}

pub(crate) struct NavBarToHomeTouchController {
    same: Weak<Self>,
    launcher: Weak<Launcher>,
    detector: OnceCell<SingleAxisSwipeDetector>,
    start: Cell<LauncherState>,
    no_intercept: Cell<bool>,
    canceled: Cell<bool>,
    animation: RefCell<Option<Rc<WorkspacePlayback>>>,
}

impl NavBarToHomeTouchController {
    pub(crate) fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>> {
        let controller = Rc::new_cyclic(|same| Self {
            same: same.clone(), launcher: Rc::downgrade(launcher), detector: OnceCell::new(),
            start: Cell::new(Normal), no_intercept: Cell::new(true),
            canceled: Cell::new(false), animation: RefCell::new(None),
        });
        let listener: Rc<dyn Listener> = controller.clone();
        let detector = SingleAxisSwipeDetector::new(launcher, Rc::downgrade(&listener), Direction::Vertical)?;
        controller.detector.set(detector).unwrap_or_else(|_| unreachable!());
        Ok(controller)
    }

    fn detector(&self) -> &SingleAxisSwipeDetector { self.detector.get().expect("swipe detector assigned") }

    fn clear_state(&self) -> Result {
        self.animation.borrow_mut().take();
        self.detector().set_detectable_scroll_conditions(0, false);
        self.detector().finished_scrolling()
    }
}

impl Listener for NavBarToHomeTouchController {
    fn on_drag_start(&self, _start: bool, _: f32) -> Result {
        let launcher = launcher(&self.launcher)?;
        let weak = self.same.clone();
        let height = i64::from(launcher.device_profile()?.height_px);
        let manager = launcher.state_manager()?;
        let player = unsafe { manager.begin_workspace_playback(self.start.get(), Normal, height * 2,
            move || weak.upgrade().map_or(Ok(()), |owner| owner.clear_state()))? };
        self.animation.replace(Some(player));
        Ok(())
    }

    fn on_drag(&self, displacement: f32, _: f32, _: BorrowedMotionEvent<'_>) -> Result<bool> {
        let Some(player) = self.animation.borrow().clone() else { return Ok(false); };
        let launcher = launcher(&self.launcher)?;
        let fraction = -displacement.min(0.0) / launcher.device_profile()?.height_px.max(1) as f32;
        player.set_fraction(fraction)?;
        Ok(true)
    }

    fn on_drag_end(&self, velocity: f32) -> Result {
        let Some(player) = self.animation.borrow().clone() else { return self.clear_state(); };
        let launcher = launcher(&self.launcher)?;
        let fraction = player.fraction();
        let interpolated = 1.0 - (1.0 - fraction.clamp(0.0, 1.0)).powi(3);
        let success = !self.canceled.get()
            && (interpolated >= 0.5 || velocity < 0.0 && self.detector().inherited.is_fling(velocity));
        if success {
            unsafe {
                let recents = launcher.overview_panel()?;
                recents.fields().finish_recents_animation(recents.view(), true, None)?;
            }
            launcher.close_open_floating_views(true, crate::abstract_floating_view::TYPE_ALL)?;
        }
        let duration = if success {
            let distance = (1.0 - fraction.clamp(0.0, 1.0)) * launcher.device_profile()?.height_px as f32;
            (distance / velocity.abs().max(1.0)).clamp(80.0, 320.0) as i64
        } else { 80 };
        unsafe { player.settle(fraction, success, duration, velocity) }
    }
}

impl TouchController for NavBarToHomeTouchController {
    fn on_controller_intercept_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        if event.action_masked()? == 0 {
            let launcher = launcher(&self.launcher)?;
            let start = launcher.state_manager()?.state();
            self.start.set(start);
            let floating_mask = crate::abstract_floating_view::TYPE_ALL
                & !crate::abstract_floating_view::TYPE_ALL_APPS_EDU;
            let allowed = event.edge_flags()? & NAV_BAR_EDGE != 0 && (
                start.has_overview_ui() || start == AllApps
                    || launcher.top_open_floating_view(floating_mask)?.is_some());
            self.no_intercept.set(!allowed);
            if allowed { self.detector().set_detectable_scroll_conditions(1, false); }
        }
        if self.no_intercept.get() { return Ok(false); }
        self.on_controller_touch_event(event)?;
        Ok(self.detector().is_dragging_or_settling())
    }

    fn on_controller_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        self.canceled.set(event.action_masked()? == 3);
        self.detector().on_touch_event(event)
    }
}

pub(crate) struct NoButtonQuickSwitchTouchController {
    same: Weak<Self>,
    launcher: Weak<Launcher>,
    detector: BaseSwipeDetector,
    pause: Rc<PauseListener>,
    no_intercept: Cell<bool>,
    trackpad_accepted: Cell<Option<bool>>,
    canceled: Cell<bool>,
    x_range: f32,
    y_range: f32,
    min_pause_distance: f32,
    x_progress: Cell<f32>,
    y_progress: Cell<f32>,
    animation: RefCell<Option<Rc<WorkspacePlayback>>>,
}

impl NoButtonQuickSwitchTouchController {
    pub(crate) fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>> {
        let configuration = ViewConfiguration::get(&launcher.base.constructor_context()?)?;
        let is_rtl = crate::utilities::Utilities::is_rtl(&launcher.resources()?)?;
        let detector = BaseSwipeDetector::new(launcher, &configuration, is_rtl)?;
        let profile = launcher.device_profile()?;
        let task_bottom = launcher.with_overview_panel(|recents, view| Ok(recents.get_task_size(view)?[3]))?;
        let x_range = (profile.width_px as f32 / 2.0).max(1.0);
        let y_range = (profile.height_px - task_bottom).max(1) as f32;
        let pause = PauseListener::new(launcher, || Ok(()))?;
        let min_pause_distance = dimension(launcher, "motion_pause_detector_min_displacement_from_app")?;
        Ok(Rc::new_cyclic(|same| Self {
            same: same.clone(), launcher: Rc::downgrade(launcher), detector, pause,
            no_intercept: Cell::new(true), canceled: Cell::new(false), trackpad_accepted: Cell::new(None),
            x_range, y_range, min_pause_distance, x_progress: Cell::new(0.0), y_progress: Cell::new(0.25),
            animation: RefCell::new(None),
        }))
    }

    fn clear_state(&self) -> Result {
        self.animation.borrow_mut().take();
        self.pause.clear()?;
        self.detector.finished_scrolling(self)
    }
}

impl Callbacks for NoButtonQuickSwitchTouchController {
    fn should_scroll_start(&self, [x, y]: [f32; 2]) -> bool {
        x >= self.detector.touch_slop && x > y.abs()
    }

    fn drag_start(&self, recatch: bool, _: [f32; 2]) -> Result {
        self.pause.clear()?;
        if recatch { return Ok(()); }
        let launcher = launcher(&self.launcher)?;
        self.x_progress.set(0.0);
        self.y_progress.set(0.25);
        let weak = self.same.clone();
        let player = unsafe { launcher.state_manager()?.begin_workspace_playback(
            Normal, QuickSwitchFromHome, (self.x_range.max(self.y_range) * 2.0) as i64,
            move || weak.upgrade().map_or(Ok(()), |owner| owner.clear_state()))? };
        self.animation.replace(Some(player));
        Ok(())
    }

    fn dragging(&self, [x, y]: [f32; 2], event: BorrowedMotionEvent<'_>) -> Result {
        let Some(player) = self.animation.borrow().clone() else { return Ok(()); };
        let launcher = launcher(&self.launcher)?;
        let x_progress = x.max(0.0) / self.x_range;
        let y_progress = 0.25 + (-y).max(0.0) / self.y_range * 0.75;
        self.x_progress.set(x_progress);
        self.y_progress.set(y_progress);
        player.set_fraction(x_progress)?;
        unsafe {
            self.pause.add_position(event, -y < self.min_pause_distance)?;
            let max = launcher.with_overview_panel(|recents, view| recents.max_scale_for_fullscreen(view, &launcher))?;
            launcher.with_overview_panel(|recents, view| {
                let y = y_progress.clamp(0.0, 1.0);
                let scale = max + (1.0 - max) * y;
                recents.set_content_alpha(view, 1.0)?;
                recents.set_adjacent_page_horizontal_offset(view, 1.0 - x_progress.clamp(0.0, 1.0))?;
                recents.set_recents_scale(view, scale)?;
                recents.set_fullscreen_progress(view, 1.0 - y)
            })
        }
    }

    fn drag_end(&self, [x, y]: [f32; 2]) -> Result {
        let Some(player) = self.animation.borrow().clone() else { return self.clear_state(); };
        let launcher = launcher(&self.launcher)?;
        let horizontal_fling = self.detector.is_fling(x);
        let vertical_fling = self.detector.is_fling(y);
        let paused = self.pause.paused.get();
        self.pause.clear()?;
        if !self.canceled.get() && paused && !horizontal_fling && !vertical_fling {
            return unsafe { launcher.state_manager()?.go_to_state_with_animation(Overview, true, None) };
        }
        let commit = !self.canceled.get() && match (horizontal_fling, vertical_fling) {
            (true, true) => x >= 0.0 && (y > 0.0 || x.abs() > y.abs()),
            (true, false) => x > 0.0,
            (false, true) => y > 0.0,
            (false, false) => self.x_progress.get() > 0.5 && self.y_progress.get() <= 1.0,
        };
        let start = (self.x_progress.get() + x * 16.0 / self.x_range).clamp(0.0, 1.0);
        let remaining = ((if commit { 1.0 } else { 0.0 }) - start).abs();
        let duration = (1200.0 / (0.5 * x.abs()).max(2.0) * remaining.max(0.2)).max(100.0) as i64;
        unsafe { player.settle(start, commit, duration, x) }
    }
}

impl TouchController for NoButtonQuickSwitchTouchController {
    fn on_controller_intercept_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        let action = event.action_masked()?;
        if action == 0 {
            let launcher = launcher(&self.launcher)?;
            self.trackpad_accepted.set(None);
            let allowed = launcher.is_in_state(Normal)? && event.edge_flags()? & NAV_BAR_EDGE != 0
                && system_ui_flags(&launcher)? & OVERVIEW_DISABLED == 0
                && !launcher.class_statics().desktop_task_fields.mode_supported()?;
            self.no_intercept.set(!allowed);
            self.detector.set_ignore_slop_when_settling(false);
        } else if action == 2 && self.trackpad_accepted.get().is_none() && event.classification()? == 4 {
            // MotionEvent.CLASSIFICATION_MULTI_FINGER_SWIPE and AXIS_GESTURE_SWIPE_FINGER_COUNT.
            let accepted = event.axis_value(53, 0)? == 4.0;
            self.trackpad_accepted.set(Some(accepted));
            self.no_intercept.set(self.no_intercept.get() || !accepted);
        }
        if self.no_intercept.get() { return Ok(false); }
        self.on_controller_touch_event(event)?;
        Ok(self.detector.is_dragging_or_settling())
    }

    fn on_controller_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        self.canceled.set(event.action_masked()? == 3);
        self.detector.on_touch_event(event, self)
    }
}
