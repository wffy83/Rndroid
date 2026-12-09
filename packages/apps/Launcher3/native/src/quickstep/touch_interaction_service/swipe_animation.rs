// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Fullscreen task swipe-up on the original Shell RecentsAnimationController.
use super::{EndTarget, TouchInteractionService, Unlocked};
use super::swipe_input::Release;
use crate::quickstep::util::recents_oriented_state::Handler;
use crate::{
    anim::pending_animation::{AnimationEvents, FloatTarget, PendingAnimation},
    launcher::{CreatedLauncher, Launcher},
    launcher_state::LauncherState,
    quickstep::{task_animation_manager::{RecentsAnimationController, RecentsAnimationEvent, RecentsAnimationTargets},
        views::recents_view::RecentsView},
    util::{activity_tracker::SchedulerCallback, looper_executor::Runnable},
};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_transition_player_sdk::RemoteAnimationTarget;
use native_value_animator_client::AnimatorSet;
use native_view_client::ViewWeak;
use std::{cell::Cell, rc::Rc, sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct Scene {
    leash: SurfaceControl,
    transaction: Transaction,
    screen: [i32; 4],
    local: [i32; 2],
    task: [i32; 4],
    drag_length: f32,
    fullscreen_radius: f32,
    task_radius: f32,
}

#[derive(Default)]
struct State {
    displacement: f32,
    input_consumer_enabled: bool,
    will_finish_to_home: Option<bool>,
    playback: Option<(Arc<RecentsAnimationController>, Arc<RecentsAnimationTargets>)>,
    bound_view: Option<ViewWeak>,
    scene: Option<Arc<Scene>>,
    awaiting_launcher: Option<Arc<dyn SchedulerCallback<Launcher>>>,
    end: Option<Release>,
    settling: bool,
    settle_animation: Option<Arc<AnimatorSet>>,
    launcher_transition: Option<(ViewWeak, i32)>,
    consumer: Option<u64>,
    inherited_displacement: f32,
    finishing: bool,
    retired: bool,
}

pub(super) struct SwipeAnimation {
    service: Weak<TouchInteractionService>,
    unlocked: Arc<Unlocked>,
    initial_task: Option<i32>,
    swipe_axis: (bool, f32),
    state: Mutex<State>,
}

struct AwaitLauncher(Weak<SwipeAnimation>);

impl SchedulerCallback<Launcher> for AwaitLauncher {
    fn init(&self, _activity: &CreatedLauncher, _started: bool) -> Result<bool> {
        if let Some(owner) = self.0.upgrade() {
            let owner_weak = self.0.clone();
            if let Some(service) = owner.service.upgrade() {
                let attached = service.attached()?;
                let source = attached.context.rooted()?.shared_application_reference();
                attached.main.post(Runnable::new(move || {
                    if let Some(owner) = owner_weak.upgrade() { owner.launcher_available()?; }
                    Ok(())
                }), &source)?;
            }
        }
        Ok(false)
    }
}

impl SwipeAnimation {
    pub(super) fn start(service: &TouchInteractionService, unlocked: Arc<Unlocked>,
        previous: Option<&Self>, swipe_axis: (bool, f32))
        -> Result<Option<Arc<Self>>> {
        if !unlocked.observer.is_home_and_overview_same() { return Ok(None); }
        let fields = crate::image::class_fields()?;
        if !fields.task_animation_manager_fields.shell_transitions_enabled()? { return Ok(None); }
        let device = &service.attached()?.device;
        let display = device.display_id()?;
        let top = native_activity_task_manager_sdk::ActivityTaskManager::get_instance()?
            .query_tasks(1, false, false, display)?.into_iter().next();
        let home_on_top = top.as_ref().is_some_and(|task| task.activity_type() == 2);
        let previous_scene = previous.and_then(|previous| {
            let state = previous.state();
            let (_, targets) = state.playback.as_ref()?;
            Some((targets.clone(), previous.initial_task, state.displacement))
        });
        let initial_task = previous_scene.as_ref().and_then(|(_, task, _)| *task)
            .or_else(|| top.as_ref().map(|task| task.task_id()));
        let animation = Arc::new(Self {
            service: service.same.clone(),
            unlocked,
            initial_task,
            swipe_axis,
            state: Mutex::new(State::default()),
        });
        if !home_on_top || animation.unlocked.animation.is_running() {
            let callback = Arc::downgrade(&animation);
            let intent = animation.unlocked.observer.overview_intent()?;
            let proxy = service.proxy()?;
            let started = animation.unlocked.animation.start_or_continue(&proxy, &intent, !home_on_top, Arc::new(move |event| {
                callback.upgrade().map_or(Ok(()), |animation| animation.on_animation(event))
            }))?;
            let Some(started) = started else {
                if let Some(previous) = previous { previous.cancel()?; }
                return Ok(None);
            };
            animation.state().consumer = Some(started.consumer);
            if let Some((controller, targets)) = started.running {
                if let Some((old_targets, _, displacement)) = previous_scene {
                    if Arc::ptr_eq(&old_targets, &targets) {
                        let mut state = animation.state();
                        state.inherited_displacement = displacement;
                        state.displacement = displacement;
                    }
                }
                animation.on_animation(&RecentsAnimationEvent::Started(controller, targets))?;
            }
        }
        if let Some(previous) = previous { previous.cancel()?; }
        Ok(Some(animation))
    }

    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(PoisonError::into_inner) }

    pub(super) fn update_displacement(&self, displacement: f32) -> Result<()> {
        let initial = self.state().inherited_displacement;
        self.apply_displacement((initial + displacement).max(0.0))
    }

    fn apply_displacement(&self, displacement: f32) -> Result<()> {
        let scene = {
            let mut state = self.state();
            if state.retired { return Ok(()); }
            state.displacement = displacement;
            state.scene.clone()
        };
        let applied = scene.as_ref().map_or(Ok(()), |scene| scene.apply(displacement));
        applied.and(self.update_swipe_policy())
    }

    fn update_swipe_policy(&self) -> Result<()> {
        // RecentsView.UPDATE_SYSUI_FLAGS_THRESHOLD is measured back from Overview.
        const WILL_FINISH_THRESHOLD: f32 = 1.0 - 0.85;
        let (controller, consumer, enable_input, finish_to_home) = {
            let mut state = self.state();
            let Some((controller, _)) = state.playback.clone() else { return Ok(()); };
            let Some(consumer) = state.consumer else { return Ok(()); };
            let enable_input = state.displacement > 0.0 && !state.input_consumer_enabled;
            let will_finish_to_home = state.scene.as_ref().map(|scene|
                state.displacement / scene.drag_length() > WILL_FINISH_THRESHOLD);
            let finish_to_home = will_finish_to_home.filter(|value| state.will_finish_to_home != Some(*value));
            state.input_consumer_enabled |= enable_input;
            state.will_finish_to_home = will_finish_to_home;
            (controller, consumer, enable_input, finish_to_home)
        };
        if enable_input || finish_to_home.is_some() {
            controller.update_swipe_policy(consumer, enable_input, finish_to_home)?;
        }
        Ok(())
    }

    pub(super) fn release(self: &Arc<Self>, release: Release) -> Result<()> {
        let consumer = {
            let mut state = self.state();
            if state.retired || state.end.is_some() { return Ok(()); }
            state.end = Some(release);
            state.consumer
        };
        if matches!(release.target, EndTarget::LastTask) && consumer.is_some_and(|consumer|
            self.unlocked.animation.is_pending(consumer)) {
            return self.finish(false);
        }
        if consumer.is_some_and(|consumer| self.unlocked.animation.is_pending(consumer)) {
            return Ok(());
        }
        self.launcher_available()
    }

    fn on_animation(self: &Arc<Self>, event: &RecentsAnimationEvent) -> Result<()> {
        match event {
            RecentsAnimationEvent::Started(controller, targets) => {
                let active = {
                    let mut state = self.state();
                    if state.retired {
                        false
                    } else {
                        state.playback = Some((controller.clone(), targets.clone()));
                        true
                    }
                };
                if !active { return Ok(()); }
                let started = self.launcher_available().and(self.update_swipe_policy());
                if started.is_err() { return started.and(self.finish(false)); }
                started
            }
            RecentsAnimationEvent::TasksAppeared(targets) => {
                self.launcher_available()?;
                let bound = self.state().bound_view.clone();
                Self::with_bound_view(bound.as_ref(), |recents, view| unsafe {
                    recents.on_recents_tasks_appeared(view, targets)
                })
            }
            RecentsAnimationEvent::Canceled(snapshots) => {
                self.detach(snapshots)
            }
            RecentsAnimationEvent::ConsumerSwitched | RecentsAnimationEvent::Finished => {
                self.detach(&[])
            }
        }
    }

    fn detach(&self, snapshots: &[(i32, native_task_snapshot_sdk::TaskSnapshot)]) -> Result<()> {
        let (bound, playback) = self.bound_playback();
        let detached = Self::with_bound_view(bound.as_ref(), |recents, view| {
            let Some((controller, _)) = playback.as_ref() else { return Ok(()); };
            unsafe { recents.cancel_bound_recents_animation(view, controller, snapshots) }
        });
        detached.and(self.retire())
    }

    fn launcher_available(self: &Arc<Self>) -> Result<()> {
        if self.state().retired { return Ok(()); }
        let Some(activity) = Launcher::created_activity()? else { return self.await_launcher(); };
        self.clear_awaiting_launcher()?;
        let (bound, playback) = self.bound_playback();
        if let Some(bound) = &bound {
            if !Self::launcher_owns_view(&activity, bound)? { return self.finish(false); }
        } else {
            if let Some((controller, targets)) = playback.as_ref() {
                self.attach_targets(&activity, controller, targets)?;
            }
        }
        let end = self.state().end;
        if let Some(end) = end { self.settle(&activity, end)?; }
        Ok(())
    }

    fn bound_playback(&self) -> (Option<ViewWeak>,
        Option<(Arc<RecentsAnimationController>, Arc<RecentsAnimationTargets>)>) {
        let state = self.state();
        (state.bound_view.clone(), state.playback.clone())
    }

    fn with_bound_view(bound: Option<&ViewWeak>,
        callback: impl FnOnce(&RecentsView, &native_view_client::View) -> Result<()>) -> Result<()> {
        let Some(bound) = bound.filter(|view| view.is_alive()) else { return Ok(()); };
        RecentsView::with_view(&bound.rooted()?, callback)
    }

    fn launcher_owns_view(activity: &CreatedLauncher, bound: &ViewWeak) -> Result<bool> {
        unsafe {
            activity.with_activity(|launcher| launcher.with_overview_panel(|recents, _| {
                Ok(recents.original_view()?.identity() == bound.identity())
            }))
        }
    }

    fn await_launcher(self: &Arc<Self>) -> Result<()> {
        if self.state().awaiting_launcher.is_some() { return Ok(()); }
        let callback: Arc<dyn SchedulerCallback<Launcher>> = Arc::new(AwaitLauncher(Arc::downgrade(self)));
        self.state().awaiting_launcher = Some(callback.clone());
        unsafe { crate::image::class_fields()?.activity_tracker()?.register_callback(Some(callback)) }
    }

    fn clear_awaiting_launcher(&self) -> Result<()> {
        let callback = self.state().awaiting_launcher.take();
        if callback.is_some() {
            crate::image::class_fields()?.activity_tracker()?.unregister_callback(&callback)?;
        }
        Ok(())
    }

    fn attach_targets(&self, activity: &CreatedLauncher,
        controller: &Arc<RecentsAnimationController>, targets: &Arc<RecentsAnimationTargets>) -> Result<()> {
        let scene = unsafe {
            activity.with_activity(|launcher| {
                launcher.with_overview_panel(|recents, view| {
                    self.state().bound_view = Some(recents.original_view()?);
                    let target = targets.closing_task(self.initial_task);
                    recents.set_recents_animation_targets(view, controller, targets,
                        target.map(|target| target.task_id))?;
                    let Some(target) = target else { return Ok(None); };
                    let destination = recents.get_task_size(view)?;
                    let context = launcher.base.constructor_context()?;
                    let radius = native_systemui_shared::quick_step_contract::window_corner_radius(&context)?;
                    let task_radius = crate::quickstep::views::fullscreen_draw_params::FullscreenDrawParams::new(&context)?.corner_radius;
                    let profile = launcher.device_profile()?;
                    let [left, _, right, bottom] = destination;
                    let (side_bar, direction) = self.swipe_axis;
                    let distance = if profile.is_vertical_bar_layout() && side_bar {
                        if direction > 0.0 { left } else { profile.width_px - right }
                    } else {
                        match recents.get_paged_orientation_handler() {
                            Handler::Portrait => profile.height_px - bottom,
                            Handler::Landscape => left,
                            Handler::Seascape => profile.width_px - right,
                        }
                    };
                    Scene::new(target, destination, distance, radius, task_radius).map(Some)
                })
            })
        }?;
        if let Some(scene) = scene {
            let displacement = {
                let mut state = self.state();
                state.scene = Some(Arc::new(scene));
                state.displacement
            };
            self.apply_displacement(displacement)?;
        }
        Ok(())
    }

    fn settle(self: &Arc<Self>, activity: &CreatedLauncher, release: Release) -> Result<()> {
        let scene = {
            let mut state = self.state();
            if state.settling { return Ok(()); }
            state.settling = true;
            state.scene.clone().map(|scene| (scene, state.displacement))
        };
        if let Some((scene, displacement)) = scene {
            let destination = if matches!(release.target, EndTarget::LastTask) { 0.0 }
                else { scene.drag_length() };
            let start = displacement.clamp(0.0, scene.drag_length());
            let distance = (destination - start).abs();
            if distance >= 1.0 {
                let animation = unsafe { self.animate_end(activity, release, scene, start, destination) };
                if animation.is_err() { let _ = self.finish(false); }
                return animation;
            }
        }
        self.finish_in_launcher(release.target)
    }

    unsafe fn animate_end(self: &Arc<Self>, activity: &CreatedLauncher, release: Release,
        scene: Arc<Scene>, start: f32, destination: f32) -> Result<()> {
        // The original non-fling settle scales the maximum duration by the remaining shift.
        const MAX_DURATION: f32 = 350.0;
        let delta = ((destination - start) / scene.drag_length()).abs();
        let distance = destination - start;
        let duration = release.fling_speed.filter(|velocity| distance * velocity > 0.0)
            .map_or(delta * MAX_DURATION * 1.42, |velocity| 2.0 * (distance / velocity).abs());
        let duration = duration.round().clamp(1.0, MAX_DURATION) as i64;
        let progress = Rc::new(Cell::new(start));
        let read = progress.clone();
        let write = progress.clone();
        let moving = Arc::downgrade(self);
        let property = FloatTarget::new(Rc::as_ptr(&progress) as usize, || Ok(true), move || Ok(read.get()),
            move |value| {
                if let Some(owner) = moving.upgrade() {
                    if !owner.state().retired {
                        scene.apply(value)?;
                        owner.state().displacement = value;
                        write.set(value);
                    }
                }
                Ok(())
            });
        let mut animation = PendingAnimation::new(duration)?;
        let interpolation = native_interpolator_client::Interpolator::cubic(0.0, 0.0, 0.2, 1.0)
            .map_err(CallbackFailure::new)?;
        animation.set_float(property, "currentShift", destination, &interpolation)?;
        let owner = Arc::downgrade(self);
        let events = AnimationEvents::new(|| Ok(()), move |success| {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            let animation = owner.state().settle_animation.take();
            drop(animation);
            if owner.state().retired { return Ok(()); }
            if success { owner.finish_in_launcher(release.target) } else { owner.finish(false) }
        });
        animation.add_listener(&events)?;
        let (animation, _) = animation.build()?;
        let animation = Arc::new(animation);
        self.state().settle_animation = Some(animation.clone());
        unsafe { activity.with_activity(|launcher| {
            let root = launcher.activity_source()?.rooted()?;
            animation.start_rooted(&root, launcher.application_context().source_binding())
        }) }
    }

    fn finish_in_launcher(self: &Arc<Self>, target: EndTarget) -> Result<()> {
        if matches!(target, EndTarget::LastTask) { return self.finish(false); }
        let Some(activity) = Launcher::created_activity()? else {
            return self.finish(false);
        };
        let bound = self.state().bound_view.clone();
        if let Some(bound) = &bound {
            if !Self::launcher_owns_view(&activity, bound)? { return self.finish(false); }
        }
        let next = if matches!(target, EndTarget::Recents) {
            LauncherState::Overview
        } else {
            LauncherState::Normal
        };
        let owner = self.clone();
        let started = unsafe { activity.with_activity(|launcher| {
            let view = launcher.with_overview_panel(|recents, _| recents.original_view())?;
            let transition = launcher.state_manager()?.start_recents_state_transition(
                next, Box::new(move |success| owner.finish(success)))?;
            if let Some(generation) = transition {
                self.state().launcher_transition = Some((view, generation));
            }
            Ok(())
        }) };
        if started.is_err() { let _ = self.finish(false); }
        started
    }

    fn finish(&self, to_launcher: bool) -> Result<()> {
        let (bound, playback, consumer, target) = {
            let mut state = self.state();
            if state.retired || state.finishing { return Ok(()); }
            state.finishing = true;
            let target = state.end.map_or(EndTarget::LastTask, |release| release.target);
            (state.bound_view.clone(), state.playback.clone(), state.consumer,
                if to_launcher { target } else { EndTarget::LastTask })
        };
        let complete = Self::with_bound_view(bound.as_ref(), |recents, view| {
            let Some((controller, targets)) = playback.as_ref() else { return Ok(()); };
            let Some(consumer) = consumer else { return Ok(()); };
            if !self.unlocked.animation.is_current(consumer, controller) {
                return unsafe { recents.cancel_bound_recents_animation(view, controller, &[]) };
            }
            unsafe { recents.finish_atomic_recents_animation(view, controller, targets, to_launcher) }
        });
        let finish = consumer.map_or(Ok(()), |consumer|
            self.unlocked.animation.finish_consumer(consumer, to_launcher, matches!(target, EndTarget::Home)));
        complete.and(finish).and(self.retire())?;
        if let Some(service) = self.service.upgrade() {
            service.attached()?.device.finish_swipe_rotation(target)?;
        }
        Ok(())
    }

    fn retire(&self) -> Result<()> {
        let (scene, old_playback, animator, bound, transition) = {
            let mut state = self.state();
            state.retired = true;
            (state.scene.take(), state.playback.take(), state.settle_animation.take(),
                state.bound_view.take(), state.launcher_transition.take())
        };
        let canceled = animator.map_or(Ok(()), |animation| animation.cancel());
        let launcher = transition.map_or(Ok(()), |(view, generation)| {
            Self::with_bound_view(Some(&view), |recents, _| {
                recents.cancel_launcher_transition(generation)
            })
        });
        let closed = scene.map_or(Ok(()), |scene| scene.transaction.close());
        drop(old_playback);
        drop(bound);
        let callback = self.clear_awaiting_launcher();
        let input = self.service.upgrade().map_or(Ok(()), |service| {
            let monitor = {
                let mut fields = service.fields();
                if fields.swipe_animation.as_ref().is_some_and(|active| std::ptr::eq(active.as_ref(), self)) {
                    fields.swipe_animation.take();
                }
                fields.monitor.clone()
            };
            monitor.map_or(Ok(()), |monitor| monitor.cancel_animation(service.attached()?, self))
        });
        canceled.and(launcher).and(closed).and(callback).and(input)
    }

    pub(super) fn cancel(&self) -> Result<()> { self.finish(false) }
}

impl Scene {
    fn new(target: &RemoteAnimationTarget, task: [i32; 4], distance: i32, fullscreen_radius: f32, task_radius: f32)
        -> Result<Self> {
        let leash = target.leash.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let screen = target.screen_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let local = target.local_bounds.map(|bounds| [bounds[0], bounds[1]])
            .or(target.position).unwrap_or([screen[0], screen[1]]);
        Ok(Self { leash, transaction: Transaction::new()?, screen, local, task,
            drag_length: distance.max(1) as f32, fullscreen_radius, task_radius })
    }

    fn apply(&self, displacement: f32) -> Result<()> {
        let [left, top, right, bottom] = self.screen;
        let width = (right - left).max(1);
        let height = (bottom - top).max(1);
        let progress = (displacement / self.drag_length()).clamp(0.0, 1.0);
        let bounds = std::array::from_fn::<_, 4, _>(|edge| {
            self.screen[edge] as f32 + (self.task[edge] - self.screen[edge]) as f32 * progress
        });
        let sx = (bounds[2] - bounds[0]) / width as f32;
        let sy = (bounds[3] - bounds[1]) / height as f32;
        let radius = self.fullscreen_radius + (self.task_radius - self.fullscreen_radius) * progress;
        let leash = Some(&self.leash);
        self.transaction.set_position(leash, self.local[0] as f32 + bounds[0] - left as f32,
            self.local[1] as f32 + bounds[1] - top as f32)?;
        self.transaction.set_matrix(leash, sx, 0.0, 0.0, sy)?;
        self.transaction.set_window_crop_size(leash, width, height)?;
        self.transaction.set_corner_radius(leash, radius / sx.max(f32::EPSILON))?;
        self.transaction.show(leash)?;
        self.transaction.apply()
    }

    fn drag_length(&self) -> f32 { self.drag_length }
}
