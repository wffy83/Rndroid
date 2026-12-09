// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AbstractStateChangeTouchController fields, flattened into the SAME
//! concrete APP controller. This does not create a second controller or Animator.
use super::single_axis_swipe_detector::{Direction, Listener, SingleAxisSwipeDetector};
use crate::{launcher::Launcher, launcher_state::LauncherState, util::fling_block_check::FlingBlockCheck};
use crate::statemanager::state_manager::WorkspacePlayback;
use native_handler_runtime::CallbackFailure;
use once_cell::unsync::OnceCell;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub(crate) trait CancelState { fn clear_state(&self) -> Result<(), CallbackFailure>; }
/// LauncherAnimUtils.newCancelListener's actual anonymous-class fields. Its
/// weak inward binding is never exported without its controller's field source.
pub(crate) struct CancelListener { dispatched: Cell<bool>, callback: Weak<dyn CancelState> }
impl CancelListener {
    pub fn new(callback: Weak<dyn CancelState>) -> Rc<Self> {
        Rc::new(Self { dispatched: Cell::new(false), callback })
    }
    pub fn on_animation_cancel(&self) -> Result<(), CallbackFailure> {
        if !self.dispatched.get() {
            self.dispatched.set(true);
            self.callback.upgrade().ok_or_else(|| crate::boundary(
                "cancel listener escaped its original controller field source"))?.clear_state()?;
        }
        Ok(())
    }
}
pub(crate) struct AbstractStateChangeFields {
    launcher: RefCell<Option<Weak<Launcher>>>,
    _clear_state_on_cancel_listener: Rc<CancelListener>,
    _fling_block_check: FlingBlockCheck,
    detector: OnceCell<SingleAxisSwipeDetector>,
    swipe_direction: Cell<Option<Direction>>,
    _start_container_type: Cell<i32>,
    _start_state: Cell<Option<LauncherState>>,
    _from_state: Cell<Option<LauncherState>>,
    _to_state: Cell<Option<LauncherState>>,
    current_animation: RefCell<Option<Rc<WorkspacePlayback>>>,
    canceled: Cell<bool>,
    _going_between_states: Cell<bool>,
    _progress_multiplier: Cell<f32>,
    _no_intercept: Cell<bool>,
    _is_log_container_set: Cell<bool>,
    _start_progress: Cell<f32>,
    _displacement_shift: Cell<f32>,
    _can_block_fling: Cell<bool>,
    _all_apps_overshoot_started: Cell<bool>,
}
impl AbstractStateChangeFields {
    /// Original field-initializer order, before the superclass constructor body.
    pub fn zeroed(cancel: Weak<dyn CancelState>) -> Self {
        let listener = CancelListener::new(cancel);
        let fling = FlingBlockCheck::default();
        Self { launcher: RefCell::new(None), _clear_state_on_cancel_listener: listener,
            _fling_block_check: fling, detector: OnceCell::new(), swipe_direction: Cell::new(None),
            _start_container_type: Cell::new(0), _start_state: Cell::new(None), _from_state: Cell::new(None),
            _to_state: Cell::new(None), current_animation: RefCell::new(None), canceled: Cell::new(false),
            _going_between_states: Cell::new(true),
            _progress_multiplier: Cell::new(0.), _no_intercept: Cell::new(false), _is_log_container_set: Cell::new(false),
            _start_progress: Cell::new(0.), _displacement_shift: Cell::new(0.), _can_block_fling: Cell::new(false),
            _all_apps_overshoot_started: Cell::new(false) }
    }
    pub fn initialize(&self, launcher: &Rc<Launcher>, listener: Weak<dyn Listener>, direction: Direction)
        -> Result<(), CallbackFailure> {
        let old = self.launcher.replace(Some(Rc::downgrade(launcher))); drop(old);
        let detector = SingleAxisSwipeDetector::new(launcher, listener, direction)?;
        self.detector.set(detector).unwrap_or_else(|_| unreachable!("original final detector assigned once"));
        self.swipe_direction.set(Some(direction));
        Ok(())
    }
    pub fn launcher(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.launcher.borrow().as_ref().and_then(Weak::upgrade).ok_or_else(|| crate::boundary(
            "state touch controller lost its enclosing original Activity source"))
    }
}

impl AbstractStateChangeFields {
    pub fn has_animation(&self)->bool{self.current_animation.borrow().is_some()}
    pub(super) fn detector(&self) -> &SingleAxisSwipeDetector {
        self.detector.get().expect("the Activity installed its original swipe detector")
    }

    pub(super) fn start_state(&self) -> Option<LauncherState> { self._start_state.get() }
    pub fn on_touch(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        self.canceled.set(event.action_masked()? == 3);
        self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_touch_event(event)
    }

    pub(super) fn clear_gesture(&self) -> Result<(), CallbackFailure> {
        let old = self.current_animation.borrow_mut().take();
        self._from_state.set(None);
        self._to_state.set(None);
        self._start_progress.set(0.0);
        self._displacement_shift.set(0.0);
        drop(old);
        self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.finished_scrolling()
    }

    pub(super) unsafe fn begin_vertical_swipe(&self, displacement: f32,
        target: impl FnOnce(LauncherState, bool) -> Result<LauncherState, CallbackFailure>,
        on_finished: impl Fn() -> Result<(), CallbackFailure> + 'static) -> Result<(), CallbackFailure> {
        let launcher = self.launcher()?;
        let manager = launcher.state_manager()?;
        self._start_state.set(Some(manager.state()));
        self._is_log_container_set.set(false);
        self._fling_block_check.unblock_fling();
        if let Some(playback) = self.current_animation.borrow().clone() {
            playback.stop_player()?;
            self._start_progress.set(playback.fraction());
            return Ok(());
        }
        let from = manager.state();
        let to = target(from, displacement < 0.0)?;
        if from == to {
            return self.clear_gesture();
        }
        let range = launcher.all_apps_controller()?.shift_range();
        let mut delta = (to.vertical_progress()? - from.vertical_progress()?) * range;
        if to == LauncherState::Hint && from == LauncherState::Normal {
            delta = -(launcher.device_profile()?.height_px as f32);
        } else if delta == 0.0 {
            let profile = launcher.device_profile()?;
            let height = {
                let layout = profile.layout();
                layout.all_apps_cell_height_px as f32 - layout.all_apps_icon_text_size_px as f32
            };
            let bottom_inset = if LauncherState::navigation_mode(&launcher)?
                == crate::util::display_controller::NavigationMode::NoButton {
                profile.insets()[3]
            } else { 0 };
            delta = (from.saved_ordinal() - to.saved_ordinal()).signum() as f32
                * (height - bottom_inset as f32);
        }
        if delta == 0.0 {
            return self.clear_gesture();
        }
        let playback = unsafe { manager.begin_workspace_playback(from, to, (2.0 * range) as i64, on_finished) }?;
        self.current_animation.replace(Some(playback));
        self._from_state.set(Some(from));
        self._to_state.set(Some(to));
        self._progress_multiplier.set(delta.recip());
        self._start_progress.set(0.0);
        self._displacement_shift.set(0.0);
        self._can_block_fling.set(from == LauncherState::Normal);
        Ok(())
    }

    pub(super) fn update_vertical_swipe(&self, displacement: f32) -> Result<bool, CallbackFailure> {
        let Some(playback) = self.current_animation.borrow().clone() else { return Ok(false); };
        if !self._is_log_container_set.replace(true) {
            if let Some(state) = self._start_state.get() {
                self._start_container_type.set(state.stats_log_ordinal()?);
            }
        }
        let fraction = self._start_progress.get() + self._progress_multiplier.get()
            * (displacement - self._displacement_shift.get());
        playback.set_fraction(fraction)?;
        if (0.0..1.0).contains(&fraction) {
            self._fling_block_check.on_event();
        } else if self._can_block_fling.get() && fraction < 0.0 {
            self._fling_block_check.block_fling();
        }
        Ok(true)
    }

    pub(super) unsafe fn end_vertical_swipe(&self, velocity: f32) -> Result<(), CallbackFailure> {
        use LauncherState::{AllApps, Normal};
        let Some(playback) = self.current_animation.borrow().clone() else { return self.clear_gesture(); };
        let from = self._from_state.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let to = self._to_state.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let launcher = self.launcher()?;
        let fraction = playback.fraction();
        let detector = self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fling = detector.inherited.is_fling(velocity);
        let blocked = fling && self._fling_block_check.is_blocked();
        let tablet = launcher.device_profile()?.is_tablet;
        let threshold = match (from, to, tablet) {
            (AllApps, _, true) | (_, AllApps, true) => 0.3,
            (Normal, AllApps, false) => super::all_apps_swipe_config::MANUAL_THRESHOLD,
            (AllApps, Normal, false) => 1.0 - super::all_apps_swipe_config::MANUAL_THRESHOLD,
            _ => 0.5,
        };
        let multiplier = self._progress_multiplier.get();
        let commit = !self.canceled.get() && if fling && !blocked {
            velocity.signum() == multiplier.signum()
        } else {
            fraction > threshold
        };
        let goal = if commit { 1.0_f32 } else { 0.0 };
        let remaining = (goal - fraction.clamp(0.0, 1.0)).abs();
        let duration = if commit && to == LauncherState::Hint {
            to.transition_duration(&launcher, true)?
        } else if remaining == 0.0 {
            0
        } else {
            (1200.0 / (0.5 * velocity.abs()).max(2.0) * remaining.max(0.2)).max(100.0) as i64
        };
        let start = (fraction + velocity * multiplier * 16.0).clamp(0.0, 1.0);
        unsafe { playback.settle(start, commit, duration, velocity) }
    }
    pub fn intercept(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>,
        can_intercept:impl FnOnce()->Result<bool,CallbackFailure>,
        target:impl Fn(LauncherState,bool)->Result<LauncherState,CallbackFailure>)->Result<bool,CallbackFailure>{
        let detector=self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if event.action()?==0{
            self._no_intercept.set(!can_intercept()?);
            if self._no_intercept.get(){return Ok(false);}
            let (directions,ignore)=if self.has_animation(){(3,true)}else{
                let from=self.launcher()?.state_manager()?.state();let mut directions=0;
                if target(from,true)?!=from{directions|=1;}
                if target(from,false)?!=from{directions|=2;}
                if directions==0{self._no_intercept.set(true);return Ok(false);}
                (directions,false)
            };
            detector.set_detectable_scroll_conditions(directions,ignore);
        }
        if self._no_intercept.get(){return Ok(false);}
        self.on_touch(event)?;Ok(detector.is_dragging_or_settling())
    }
}
