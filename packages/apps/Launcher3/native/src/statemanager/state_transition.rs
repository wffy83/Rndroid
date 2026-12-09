// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StateManager.goToState and QuickstepAtomicAnimationFactory for Home/Overview.
use super::{Launcher, LauncherState, StateManager};
use crate::{
    anim::pending_animation::{add_value_events, add_value_update, AnimationEvents, PendingAnimation, PreStartListeners},
    states::state_animation_config::*,
};
use native_handler_runtime::{CallbackFailure, CallbackToken, RunnableAction};
use native_interpolator_client::Interpolator;
use native_value_animator_client::{AnimatorSet, ValueAnimator};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) type Completion = Box<dyn FnOnce(bool) -> Result<()>>;

pub(super) struct ActiveTransition {
    generation: i32,
    set: AnimatorSet,
    pre_start_listeners: PreStartListeners,
    completions: RefCell<Vec<Completion>>,
}

/// The StateManager's original user-controlled AnimatorSet and its settling player.
pub(crate) struct WorkspacePlayback {
    manager: Weak<StateManager>,
    from: LauncherState,
    to: LauncherState,
    _target: AnimatorSet,
    children: Vec<ValueAnimator>,
    listeners: PreStartListeners,
    fraction: Cell<f32>,
    player: RefCell<Option<ValueAnimator>>,
    finished: Cell<bool>,
    on_finished: Box<dyn Fn() -> Result<()>>,
}

impl WorkspacePlayback {
    pub(crate) fn fraction(&self) -> f32 { self.fraction.get() }

    pub(crate) fn set_fraction(&self, fraction: f32) -> Result<()> {
        if self.finished.get() {
            return Ok(());
        }
        self.fraction.set(fraction);
        let clamped = fraction.clamp(0.0, 1.0);
        for child in &self.children {
            child.set_current_fraction(clamped)?;
        }
        Ok(())
    }

    pub(crate) fn stop_player(&self) -> Result<()> {
        let current = self.player.borrow_mut().take();
        current.map_or(Ok(()), |player| player.cancel())
    }

    pub(crate) unsafe fn settle(self: &Rc<Self>, start: f32, commit: bool, duration: i64,
        velocity: f32) -> Result<()> {
        self.stop_player()?;
        let end = if commit { 1.0 } else { 0.0 };
        let manager = self.manager.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let activity = manager._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let player = ValueAnimator::of_float_pair(start, end)?;
        player.set_duration(duration)?;
        let exponent = if velocity.abs() > 10.0 { 5 } else { 3 };
        let settle_curve = Interpolator::functional(move |t| (t - 1.0).powi(exponent) + 1.0);
        player.set_interpolator(Some(&settle_curve))?;
        let update = Rc::downgrade(self);
        add_value_update(&player, move |animator| {
            if let Some(playback) = update.upgrade() {
                playback.set_fraction(animator.animated_value()?)?;
            }
            Ok(())
        })?;
        let finish = Rc::downgrade(self);
        add_value_events(&player, AnimationEvents::new(|| Ok(()), move |ended| {
            if ended {
                let Some(playback) = finish.upgrade() else { return Ok(()); };
                unsafe { playback.finish(commit)?; }
            }
            Ok(())
        }))?;
        self.player.replace(Some(player.clone()));
        let source = activity.activity_source()?.rooted()?;
        if let Err(error) = player.start(&source, activity.application_context().source_binding()) {
            unsafe { self.finish(false) }?;
            return Err(error);
        }
        Ok(())
    }

    unsafe fn finish(self: &Rc<Self>, commit: bool) -> Result<()> {
        if self.finished.get() {
            return Ok(());
        }
        let final_fraction = if commit { 1.0 } else { 0.0 };
        let set = self.set_fraction(final_fraction);
        self.finished.set(true);
        let retired = self.player.borrow_mut().take();
        drop(retired);
        let changed = self.manager.upgrade().map_or(Ok(()), |manager|
            unsafe { manager.complete_workspace_playback(self, commit) });
        let done = (self.on_finished)();
        set.and(changed).and(done)
    }

    fn cancel(&self) -> Result<()> {
        if self.finished.replace(true) {
            return Ok(());
        }
        let released = self.stop_player();
        let callbacks = self.listeners.cancel();
        let cleared = (self.on_finished)();
        released.and(callbacks).and(cleared)
    }
}

impl StateManager {
    pub(crate) unsafe fn begin_workspace_playback(&self, from: LauncherState, to: LauncherState,
        duration: i64, on_finished: impl Fn() -> Result<()> + 'static) -> Result<Rc<WorkspacePlayback>> {
        self.cancel_animation()?;
        let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut config = StateAnimationConfig::new();
        config.user_controlled = true;
        config.duration = duration;
        if matches!((from, to), (LauncherState::Normal, LauncherState::AllApps)
            | (LauncherState::AllApps, LauncherState::Normal)) {
            crate::touch::all_apps_swipe_config::apply(&activity, to == LauncherState::AllApps, &mut config)?;
        }
        let mut pending = PendingAnimation::new(duration)?;
        pending.collect_playback_children();
        let source = unsafe { activity.activity_source()?.field_store_root() }?;
        for handler in self.handlers.get(&activity, &source)?.iter() {
            unsafe { handler.animate(to, &config, &mut pending) }?;
        }
        let (target, listeners, children) = pending.build_for_playback()?;
        let playback = Rc::new(WorkspacePlayback {
            manager: self.same.clone(), from, to, _target: target, children, listeners,
            fraction: Cell::new(0.0), player: RefCell::new(None), finished: Cell::new(false),
            on_finished: Box::new(on_finished),
        });
        self.config.playback_controller.replace(Some(playback.clone()));
        self.config._target_state.set(Some(to));
        self.config._duration.set(duration);
        self.config._user_controlled.set(true);
        let start = unsafe { self.transition_start(&activity, to) }
            .and_then(|()| playback.listeners.dispatch(0))
            .and_then(|()| playback.set_fraction(0.0));
        if let Err(error) = start {
            self.cancel_animation()?;
            return Err(error);
        }
        Ok(playback)
    }

    unsafe fn complete_workspace_playback(&self, playback: &Rc<WorkspacePlayback>, commit: bool)
        -> Result<()> {
        let matching = self.config.playback_controller.borrow().as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, playback));
        if !matching {
            return Ok(());
        }
        self.config.playback_controller.borrow_mut().take();
        self.config._target_state.set(None);
        self.config._user_controlled.set(false);
        self.config._duration.set(0);
        let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if commit {
            playback.listeners.dispatch(2)?;
            unsafe { self.transition_end(&activity, playback.to) }
        } else {
            playback.listeners.cancel()?;
            unsafe { self.transition_start(&activity, playback.from) }?;
            unsafe { self.reapply_state(false) }?;
            unsafe { self.transition_end(&activity, playback.from) }
        }
    }

    pub(crate) fn should_animate_state_change(&self) -> Result<bool> {
        let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(activity.force_invisible.get() == 0 && activity.is_started())
    }

    pub(crate) unsafe fn go_to_state_with_completion(&self, state: LauncherState,
        completion: Option<Completion>) -> Result<()> {
        unsafe { self.go_to_state_with_animation(state, self.should_animate_state_change()?, completion) }
    }

    pub(crate) unsafe fn go_to_state_with_animation(&self, state: LauncherState,
        should_animate: bool, completion: Option<Completion>) -> Result<()> {
        unsafe { self.go_to_state_internal(state, should_animate, completion) }.map(|_| ())
    }

    /// Recents can stop the Launcher animation it started when its consumer
    /// changes. Joining an existing state transition leaves ownership in place.
    pub(crate) unsafe fn start_recents_state_transition(&self, state: LauncherState,
        completion: Completion) -> Result<Option<i32>> {
        unsafe { self.go_to_state_internal(state, self.should_animate_state_change()?, Some(completion)) }
    }

    pub(crate) fn cancel_recents_state_transition(&self, generation: i32) -> Result<()> {
        let owns = self.config.current_animation.borrow().as_ref()
            .is_some_and(|active| active.generation == generation);
        if owns { self.cancel_animation()?; }
        Ok(())
    }

    unsafe fn go_to_state_internal(&self, state: LauncherState,
        should_animate: bool, completion: Option<Completion>) -> Result<Option<i32>> {
        let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animated = should_animate & native_value_animator_client::are_animators_enabled();
        let from = self.state.get();
        let current = self.config.current_animation.borrow().clone();
        if from == state && self.config.playback_controller.borrow().is_none() {
            if current.is_none() {
                if let Some(completion) = completion { completion(true)?; }
                return Ok(None);
            }
            if !self.config._user_controlled.get() && animated && self.config._target_state.get() == Some(state) {
                if let (Some(current), Some(completion)) = (current, completion) {
                    current.completions.borrow_mut().push(completion);
                }
                return Ok(None);
            }
        }
        if !from.supports_workspace_transition() || !state.supports_workspace_transition() {
            return Err(crate::boundary("Requested Launcher state is unavailable"));
        }
        self.cancel_animation()?;
        if animated {
            unsafe { self.start_animated_transition(&activity, from, state, completion) }
        } else {
            self.cancel_state_elements()?;
            unsafe { self.transition_start(&activity, state) }?;
            let source = unsafe { activity.activity_source()?.field_store_root() }?;
            for handler in self.handlers.get(&activity, &source)?.iter() {
                unsafe { handler.apply(state) }?;
            }
            unsafe { self.transition_end(&activity, state) }?;
            if let Some(completion) = completion { completion(true)?; }
            Ok(None)
        }
    }

    unsafe fn start_animated_transition(&self, activity: &Rc<Launcher>, from: LauncherState,
        target: LauncherState, completion: Option<Completion>) -> Result<Option<i32>> {
        let mut config = StateAnimationConfig::new();
        config.duration = if target == self._base_state {
            from.transition_duration(activity, false)?
        } else {
            target.transition_duration(activity, true)?
        };
        unsafe { prepare_atomic_animation(activity, from, target, &mut config) }?;
        self.config._duration.set(config.duration);
        let mut pending = PendingAnimation::new(config.duration)?;
        let source = unsafe { activity.activity_source()?.field_store_root() }?;
        for handler in self.handlers.get(activity, &source)?.iter() {
            unsafe { handler.animate(target, &config, &mut pending) }?;
        }

        let generation = self.config._change_id.get();
        let start_owner = self.same.clone();
        let end_owner = self.same.clone();
        let events = AnimationEvents::new(
            move || unsafe {
                let Some(owner) = start_owner.upgrade() else { return Ok(()); };
                let Some(activity) = owner._activity.upgrade() else { return Ok(()); };
                owner.transition_start(&activity, target)
            },
            move |success| unsafe {
                let Some(owner) = end_owner.upgrade() else { return Ok(()); };
                owner.animation_finished(generation, target, success)
            },
        );
        pending.add_listener(&events)?;
        let (set, pre_start_listeners) = pending.build()?;
        let source = activity.activity_source()?.rooted_shared()?;
        let animation = Rc::new(ActiveTransition {
            generation,
            set,
            pre_start_listeners,
            completions: RefCell::new(completion.into_iter().collect()),
        });
        self.config._target_state.set(Some(target));
        let old = self.config.current_animation.replace(Some(animation.clone()));
        drop(old);
        let command = Rc::new(StartTransition { owner: self.same.clone(), transition: animation });
        match self._ui_handler.post_delayed_local(command, CallbackToken::new(), 0, &source) {
            Ok(true) => Ok(Some(generation)),
            Ok(false) => self.cancel_recents_state_transition(generation).map(|()| None),
            Err(failure) => {
                let _ = self.cancel_recents_state_transition(generation);
                Err(failure.into())
            }
        }
    }

    fn start_prepared_animation(&self, transition: &Rc<ActiveTransition>) -> Result<()> {
        let matched = self.config.current_animation.borrow().as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, transition));
        if !matched { return Ok(()); }
        let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = activity.activity_source()?.rooted()?;
        transition.set.start_rooted(&source, activity.application_context().source_binding())
    }

    unsafe fn animation_finished(&self, generation: i32, state: LauncherState, success: bool)
        -> Result<()> {
        let active = self.config.current_animation.borrow().clone()
            .filter(|active| active.generation == generation);
        let Some(active) = active else { return Ok(()); };
        // The AOSP StateManager listener completes the stable state; its
        // AnimationState listener then clears only this same animation.
        if success {
            let activity = self._activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { self.transition_end(&activity, state) }?;
        }
        let still_active = self.config.current_animation.borrow().as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, &active));
        if still_active {
            self.config.current_animation.borrow_mut().take();
        }
        active.complete(success)
    }

    unsafe fn transition_start(&self, activity: &Launcher, state: LauncherState) -> Result<()> {
        self.state.set(state);
        unsafe { activity.on_launcher_state_start(state) }?;
        self.listeners.dispatch(state, false)
    }

    pub(super) unsafe fn transition_end(&self, activity: &Launcher, state: LauncherState) -> Result<()> {
        if state != self.current_stable_state.get() {
            self.last_stable_state.set(state.history_for_state(self.current_stable_state.get()));
            self.current_stable_state.set(state);
        }
        unsafe { activity.on_launcher_state_end(state) }?;
        if state == self._base_state { self.rest_state.set(None); }
        self.listeners.dispatch(state, true)
    }

    pub(crate) fn cancel_animation(&self) -> Result<()> {
        loop {
            let old = self.config.current_animation.borrow_mut().take();
            self.config._duration.set(0);
            self.config._user_controlled.set(false);
            self.config._anim_flags.set(0);
            self.config._interpolators.borrow_mut().fill(None);
            self.config._target_state.set(None);
            self.config._change_id.set(self.config._change_id.get().wrapping_add(1));
            let playback = self.config.playback_controller.borrow_mut().take();
            if let Some(playback) = playback { playback.cancel()?; }
            let Some(old) = old else { break; };
            old.set.set_duration(0)?;
            if old.set.is_running()? {
                old.set.cancel()?;
            } else {
                old.pre_start_listeners.cancel()?;
            }
            old.complete(false)?;
            if self.config.current_animation.borrow().is_none() { break; }
        }
        Ok(())
    }
}

impl ActiveTransition {
    fn complete(&self, success: bool) -> Result<()> {
        let callbacks = std::mem::take(&mut *self.completions.borrow_mut());
        for call in callbacks { call(success)?; }
        Ok(())
    }
}

struct StartTransition {
    owner: Weak<StateManager>,
    transition: Rc<ActiveTransition>,
}

impl RunnableAction for StartTransition {
    fn run(&self) -> Result<()> {
        if let Some(owner) = self.owner.upgrade() {
            owner.start_prepared_animation(&self.transition)?;
        }
        Ok(())
    }
}

fn clamp_progress(curve: Interpolator, start: f32, end: f32) -> Interpolator {
    Interpolator::functional(move |progress| {
        curve.get_interpolation(((progress - start) / (end - start)).clamp(0.0, 1.0))
    })
}

pub(super) unsafe fn prepare_atomic_animation(activity: &Launcher, from: LauncherState, to: LauncherState,
    config: &mut StateAnimationConfig) -> Result<()> {
    let recents = activity.overview_panel()?;
    let overview = recents.fields();
    let view = recents.view();
    let gestures = LauncherState::navigation_mode(activity)?.has_gestures();
    let curves = &activity.class_statics().interpolator_fields;
    let linear = curves.linear();
    if from == LauncherState::Overview && to == LauncherState::Normal {
        unsafe { overview.finish_recents_animation(view, true, None) }?;
        config.set_interpolator(ANIM_OVERVIEW_ACTIONS_FADE, clamp_progress(linear.clone(), 0.0, 0.25));
        config.set_interpolator(ANIM_SCRIM_FADE, linear);
        config.set_interpolator(ANIM_WORKSPACE_SCALE, Interpolator::decelerate(1.0));
        config.set_interpolator(ANIM_WORKSPACE_FADE, curves.accel());
        let count = overview.task_view_count(view)?;
        if gestures && count > 0 {
            let final_frame = Interpolator::functional(|t| if t < 1.0 { 0.0 } else { 1.0 });
            config.set_interpolator(ANIM_OVERVIEW_FADE, final_frame.clone());
            config.set_interpolator(ANIM_OVERVIEW_SCALE, final_frame.clone());
            config.set_interpolator(ANIM_OVERVIEW_TRANSLATE_Y, final_frame);
            config.set_interpolator(ANIM_OVERVIEW_TRANSLATE_X, clamp_progress(curves.fast_out_slow_in()?, 0.0, 0.75));
            let scroll_duration = (i64::from(overview.next_overview_page()) * 150).min(750);
            config.duration = config.duration.max(scroll_duration);
            overview.snap_to_default_overview_page(view, config.duration as i32)?;
        } else {
            config.set_interpolator(ANIM_OVERVIEW_TRANSLATE_X, curves.accelerate_decelerate());
            config.set_interpolator(ANIM_OVERVIEW_SCALE, clamp_progress(curves.accel(), 0.0, 0.9));
            config.set_interpolator(ANIM_OVERVIEW_FADE, Interpolator::decelerate(1.7));
        }
        prepare_workspace_scale(activity)
    } else if from == LauncherState::Normal && to == LauncherState::Overview {
        let overshoot = Interpolator::overshoot(1.2);
        if gestures {
            config.set_interpolator(ANIM_WORKSPACE_SCALE, curves.accel());
            config.set_interpolator(ANIM_WORKSPACE_TRANSLATE, curves.accel());
            let count = overview.task_view_count(view)?;
            config.set_interpolator(ANIM_OVERVIEW_FADE,
                if count > 0 { Interpolator::functional(|_| 1.0) } else { overshoot.clone() });
        } else {
            config.set_interpolator(ANIM_WORKSPACE_SCALE, overshoot.clone());
            config.set_interpolator(ANIM_OVERVIEW_FADE, overshoot.clone());
            if view.visibility()? != 0 || overview.content_alpha() == 0.0 {
                overview.set_recents_scale(view, 1.33)?;
            }
        }
        for index in [ANIM_WORKSPACE_FADE, ANIM_ALL_APPS_FADE, ANIM_OVERVIEW_SCALE,
            ANIM_DEPTH, ANIM_OVERVIEW_TRANSLATE_X, ANIM_OVERVIEW_TRANSLATE_Y] {
            config.set_interpolator(index, overshoot.clone());
        }
        config.set_interpolator(ANIM_SCRIM_FADE,
            Interpolator::functional(move |t| overshoot.get_interpolation(t).min(1.0)));
        Ok(())
    } else if matches!((from, to), (LauncherState::Normal, LauncherState::AllApps)
        | (LauncherState::AllApps, LauncherState::Normal)) {
        crate::touch::all_apps_swipe_config::apply(activity, to == LauncherState::AllApps, config)
    } else {
        Ok(())
    }
}

fn prepare_workspace_scale(activity: &Launcher) -> Result<()> {
    use crate::{cell_layout::CellLayout, views::declared_view::cast_declared_view};
    {
        let workspace = activity.workspace()?.acquire_on_owner()?;
        let view = workspace.view();
        let visible = if view.visibility()? == 0 {
            let page = view.child_at(workspace.fields().paged.current_page())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            page.view().visibility()? == 0 && {
                let page = cast_declared_view::<CellLayout>(&page)?;
                page.fields().shortcuts_read(page.view())
                    .with_result_fields(|_, children| Ok(children.view().alpha()? > 0.0))?
            }
        } else { false };
        if !visible {
            view.set_scale_x(0.92)?;
            view.set_scale_y(0.92)?;
        }
    }
    let hotseat = activity.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
    if hotseat.view().visibility()? != 0 || hotseat.view().alpha()? <= 0.0 {
        hotseat.view().set_scale_x(0.92)?;
        hotseat.view().set_scale_y(0.92)?;
    }
    Ok(())
}
