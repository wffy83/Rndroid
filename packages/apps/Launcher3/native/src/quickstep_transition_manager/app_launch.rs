// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's remote launch of a single fullscreen task from its bound card.

use super::{lock, QuickstepTransitionManager, Result};
use crate::{anim::pending_animation::{AnimationEvents, FloatTarget, PendingAnimation},
    systemui::shared::system::task_stack_change_listeners::{self, Listener, MainDispatch, TaskStackChangeListener},
    util::looper_executor::Runnable};
use binder::SpIBinder;
use native_activity_options_client::ActivityOptions;
use native_application_abi::Reference;
use native_handler_runtime::Handler;
use native_remote_animation_client::{RemoteAnimationAdapter, RunnerOverride};
use native_remote_transition_client::RemoteTransition;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_transition_player_sdk::{Change, remote_transition_playback::{self as playback, AnimationRequest}};
use native_value_animator_client::AnimatorSet;
use std::{cell::Cell, ffi::c_void, rc::Rc, sync::{Arc, Mutex, Weak}};

const RECENTS_LAUNCH_DURATION: i64 = 336;
const STATUS_BAR_TRANSITION_DURATION: i64 = 120;
const STATUS_BAR_TRANSITION_PRE_DELAY: i64 = 96;

pub(crate) type LaunchCompleted = Arc<dyn Fn() -> Result<()> + Send + Sync>;

/// The same non-owning completion used when Shell merges a task into Recents.
pub(crate) struct TaskLaunch(Weak<AppLaunchAnimationRunner>);

impl TaskLaunch {
    pub(crate) fn is_pending(&self) -> bool {
        self.0.upgrade().is_some_and(|runner| lock(&runner.restarted_listener).is_some())
    }

    pub(crate) fn complete(self) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |runner| runner.cancel_and_complete())
    }
}

struct Playing {
    token: SpIBinder,
    animation: AnimatorSet,
}

pub(super) struct AppLaunchAnimationRunner {
    manager: Weak<QuickstepTransitionManager>,
    handler: Handler,
    task_id: i32,
    thumbnail_bounds: [i32; 4],
    corner_radius: f32,
    running: Mutex<Option<Playing>>,
    restarted_listener: Mutex<Option<Listener>>,
    completed: Mutex<Option<LaunchCompleted>>,
}

struct Restarted(Weak<AppLaunchAnimationRunner>);
impl TaskStackChangeListener for Restarted {
    fn on_activity_restart_attempt(&self, _main: &MainDispatch, task: Option<&native_task_organizer_sdk::TaskInfo>, _home_visible: bool,
        _cleared: bool, was_visible: bool) -> Result<()> {
        if !was_visible { return Ok(()); }
        if let (Some(runner), Some(task)) = (self.0.upgrade(), task) {
            let task_id = task.task_id();
            if task_id == runner.task_id && lock(&runner.running).is_none() {
                runner.completed()?;
            }
        }
        Ok(())
    }
}

impl QuickstepTransitionManager {
    pub(crate) unsafe fn launch_recents_task(&self, task_id: i32, display_id: i32,
        thumbnail_bounds: [i32; 4], corner_radius: f32, completed: Option<LaunchCompleted>) -> Result<Option<TaskLaunch>> {
        self.cancel_app_launch()?;
        let runner = Arc::new(AppLaunchAnimationRunner {
            manager: self.same.clone(), handler: self.handler()?, task_id, thumbnail_bounds,
            corner_radius, running: Mutex::new(None), restarted_listener: Mutex::new(None),
            completed: Mutex::new(completed),
        });
        let listener = Listener::new(Arc::new(Restarted(Arc::downgrade(&runner))), Arc::as_ptr(&runner) as usize);
        task_stack_change_listeners::get_instance()?.register_listener(Some(&listener))?;
        *lock(&runner.restarted_listener) = Some(listener);
        lock(&self.fields).app_launch_runner = Some(runner.clone());
        let result = (|| {
            let callback = Arc::downgrade(&runner);
            let source = self.activity.source().rooted_shared()?;
            let remote = playback::animation_receiver(source.as_reference(),
                "com.android.systemui.shared.system.RemoteAnimationRunnerCompat$1", move |request| {
                if let Some(runner) = callback.upgrade() { runner.post(request) }
                else { retire_unplayed(&request) }
            })?;
            let thread = unsafe { self.activity.with_main(|launcher| launcher.base.i_application_thread()) }?;
            let remote = RemoteTransition::new(Some(&remote), Some(&thread),
                Some(&"QuickstepLaunch".encode_utf16().collect::<Vec<_>>()))?;
            let declaration = RunnerOverride {
                declaration: native_binder_constructor_abi::Declaration { object: runner_reference(&runner), source_root: None },
                cancelled,
            };
            let legacy = unsafe { native_remote_animation_client::new_runner(&declaration,
                "com.android.launcher3.LauncherAnimationRunner") }?;
            let delay = RECENTS_LAUNCH_DURATION - STATUS_BAR_TRANSITION_DURATION - STATUS_BAR_TRANSITION_PRE_DELAY;
            let adapter = RemoteAnimationAdapter::new_logical(&legacy, RECENTS_LAUNCH_DURATION, delay)?;
            let mut options = ActivityOptions::make_remote_animation(Some(&adapter), Some(&remote))?;
            options.set_launch_display_id(display_id);
            let bundle = options.to_bundle()?;
            native_systemui_shared::activity_manager_wrapper::start_activity_from_recents(task_id, Some(&bundle))
        })();
        match result {
            Ok(true) => Ok(Some(TaskLaunch(Arc::downgrade(&runner)))),
            Ok(false) => runner.retire().map(|()| None),
            Err(failure) => Err::<(), _>(failure).and(runner.retire().map(|()| None)),
        }
    }

    pub(super) fn cancel_app_launch(&self) -> Result<()> {
        let runner = lock(&self.fields).app_launch_runner.take();
        if let Some(runner) = runner {
            runner.cancel_and_complete()?;
        }
        Ok(())
    }
}

impl AppLaunchAnimationRunner {
    fn post(self: &Arc<Self>, request: AnimationRequest) -> Result<()> {
        let Some(manager) = self.manager.upgrade() else { return retire_unplayed(&request); };
        let runner = self.clone();
        let queued = request.clone();
        let posted = manager.activity.source().rooted_shared().and_then(|source| {
            Runnable::new(move || unsafe { runner.on_animation_request(queued.clone()) })
                .post_async_to(&self.handler, &source)
        });
        if posted.is_err() { retire_unplayed(&request)?; }
        posted
    }

    unsafe fn on_animation_request(self: &Arc<Self>, request: AnimationRequest) -> Result<()> {
        if let Some(target) = request.merge_target.as_ref() {
            // Compat cancels the playing legacy animation and does not accept the merge.
            let released = request.start.close().and(request.info.release_all_surfaces());
            return released.and(self.cancel_playing(Some(target)));
        }
        let Some(manager) = self.manager.upgrade() else { return retire_unplayed(&request); };
        let current = lock(&manager.fields).app_launch_runner.as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, self));
        if !current { return retire_unplayed(&request); }

        let mut start_applied = false;
        let finished = Rc::new(Cell::new(false));
        let result = unsafe { self.animate(&manager, &request, &mut start_applied, &finished) };
        if result.is_err() {
            let released = if finished.replace(true) {
                Ok(())
            } else if start_applied {
                request.info.release_all_surfaces().and(complete_shell(&request.finished))
            } else {
                retire_unplayed(&request)
            };
            return result.and(released).and(self.completed());
        }
        result
    }

    unsafe fn animate(self: &Arc<Self>, manager: &QuickstepTransitionManager, request: &AnimationRequest,
        start_applied: &mut bool, finished: &Rc<Cell<bool>>) -> Result<()> {
        let target = opening_task(request, self.task_id)?;
        let Some(target) = target else {
            // A task already visible can participate without an opening change.
            finished.set(true);
            return retire_unplayed(request).and(self.completed());
        };
        if !target.leash.is_valid()? || self.thumbnail_bounds[0] >= self.thumbnail_bounds[2]
            || self.thumbnail_bounds[1] >= self.thumbnail_bounds[3] {
            finished.set(true);
            return retire_unplayed(request).and(self.completed());
        }
        let offset = root_offset(request, target.end_display)?;
        let frame = TaskWindowFrame::new(target.leash, self.thumbnail_bounds, target.end, offset,
            self.corner_radius, true)?;
        let source = manager.activity.source();
        let mut animation = unsafe { frame.pending_animation() }?;
        let token = request.token.clone();
        let completion_request = request.clone();
        let completion_sent = finished.clone();
        let end_frame = frame.clone();
        let runner = Arc::downgrade(self);
        let events = AnimationEvents::new(|| Ok(()), move |success| {
            if completion_sent.replace(true) { return Ok(()); }
            let released = end_frame.close().and(completion_request.info.release_all_surfaces());
            let reset = runner.upgrade().map_or(Ok(()), |runner| unsafe { runner.reset_launcher_after_launch(success) });
            let sent = complete_shell(&completion_request.finished);
            let completed = runner.upgrade().map_or(Ok(()), |runner| runner.completed());
            released.and(reset).and(sent).and(completed)
        });
        animation.add_listener(&events)?;
        let (animation, _) = animation.build()?;
        let root = source.rooted()?;
        frame.apply_to(&request.start, 0.0)?;
        request.start.apply()?;
        *start_applied = true;
        request.start.close()?;
        unsafe { manager.activity.with_main(|launcher|
            animation.start_rooted(&root, launcher.application_context().source_binding())) }?;
        if lock(&self.restarted_listener).is_some() {
            *lock(&self.running) = Some(Playing { token, animation });
        }
        Ok(())
    }

    unsafe fn reset_launcher_after_launch(&self, success: bool) -> Result<()> {
        if !success { return Ok(()); }
        let Some(manager) = self.manager.upgrade() else { return Ok(()); };
        unsafe { manager.activity.with_main(|launcher| {
            let states = launcher.state_manager()?;
            states.move_to_rest_state()?;
            states.reapply_state(false)
        }) }
    }

    fn cancel_playing(&self, token: Option<&SpIBinder>) -> Result<()> {
        let playing = {
            let mut running = lock(&self.running);
            if token.is_some_and(|token| !running.as_ref().is_some_and(|active| &active.token == token)) {
                return Ok(());
            }
            running.take()
        };
        if let Some(playing) = playing { playing.animation.cancel()?; }
        Ok(())
    }

    fn cancel_and_complete(&self) -> Result<()> {
        let canceled = self.cancel_playing(None);
        canceled.and(self.completed())
    }

    fn retire(&self) -> Result<()> {
        let old = lock(&self.running).take();
        drop(old);
        let listener = lock(&self.restarted_listener).take();
        let unregistered = if let Some(listener) = listener {
            task_stack_change_listeners::get_instance().and_then(|listeners| listeners.unregister_listener(Some(&listener)))
        } else { Ok(()) };
        if let Some(manager) = self.manager.upgrade() {
            let retired = {
                let mut fields = lock(&manager.fields);
                fields.app_launch_runner.as_ref().is_some_and(|active| std::ptr::eq(active.as_ref(), self))
                    .then(|| fields.app_launch_runner.take()).flatten()
            };
            drop(retired);
        }
        unregistered
    }

    fn completed(&self) -> Result<()> {
        let completed = lock(&self.completed).take();
        let retired = self.retire();
        retired.and(completed.map_or(Ok(()), |completed| completed()))
    }
}

pub(crate) struct TaskWindowFrame {
    transaction: Transaction,
    leash: SurfaceControl,
    origin: [i32; 4],
    destination: [i32; 4],
    offset: [i32; 2],
    corner_radius: f32,
    fade_duration: Option<f32>,
    progress: Cell<f32>,
}

impl TaskWindowFrame {
    pub(crate) fn new(leash: SurfaceControl, origin: [i32; 4], destination: [i32; 4],
        offset: [i32; 2], corner_radius: f32, fade_opening: bool) -> Result<Rc<Self>> {
        Self::with_fade(leash, origin, destination, offset, corner_radius, fade_opening.then_some(0.2))
    }

    pub(crate) fn centered(leash: SurfaceControl, destination: [i32; 4], offset: [i32; 2],
        center: [i32; 2]) -> Result<Rc<Self>> {
        let [x, y] = center;
        Self::with_fade(leash, [x, y, x, y], destination, offset, 0.0, Some(1.0))
    }

    fn with_fade(leash: SurfaceControl, origin: [i32; 4], destination: [i32; 4],
        offset: [i32; 2], corner_radius: f32, fade_duration: Option<f32>) -> Result<Rc<Self>> {
        Ok(Rc::new(Self {
            transaction: Transaction::new()?,
            leash,
            origin,
            destination,
            offset,
            corner_radius,
            fade_duration,
            progress: Cell::new(0.0),
        }))
    }

    pub(crate) unsafe fn pending_animation(self: &Rc<Self>) -> Result<PendingAnimation> {
        let interpolation = native_interpolator_client::Interpolator::cubic(0.3, 0.0, 0.1, 1.0)
            .map_err(native_handler_runtime::CallbackFailure::new)?;
        unsafe { self.animate(&interpolation) }
    }

    pub(crate) unsafe fn animate(
        self: &Rc<Self>, interpolator: &native_interpolator_client::Interpolator,
    ) -> Result<PendingAnimation> {
        let getter = self.clone();
        let setter = self.clone();
        let target = FloatTarget::new(Rc::as_ptr(self) as usize, || Ok(true),
            move || Ok(getter.progress.get()), move |progress| {
                setter.apply(progress)?;
                setter.progress.set(progress);
                Ok(())
            });
        let mut animation = PendingAnimation::new(RECENTS_LAUNCH_DURATION)?;
        animation.set_float(target, "taskWindowProgress", 1.0, interpolator)?;
        Ok(animation)
    }

    pub(crate) fn apply(&self, progress: f32) -> Result<()> {
        self.apply_to(&self.transaction, progress)?;
        self.transaction.apply()
    }

    pub(crate) fn close(&self) -> Result<()> { self.transaction.close() }

    fn apply_to(&self, transaction: &Transaction, progress: f32) -> Result<()> {
        let bounds = std::array::from_fn::<_, 4, _>(|index| {
            let start = self.origin[index] as f32;
            start + (self.destination[index] as f32 - start) * progress
        });
        let width = self.destination[2].wrapping_sub(self.destination[0]).max(1);
        let height = self.destination[3].wrapping_sub(self.destination[1]).max(1);
        let sx = (bounds[2] - bounds[0]) / width as f32;
        let sy = (bounds[3] - bounds[1]) / height as f32;
        let leash = Some(&self.leash);
        transaction.set_position(leash, bounds[0] - self.offset[0] as f32, bounds[1] - self.offset[1] as f32)?;
        transaction.set_matrix(leash, sx, 0.0, 0.0, sy)?;
        transaction.set_window_crop_size(leash, width, height)?;
        transaction.set_corner_radius(leash, self.corner_radius * (1.0 - progress) / sx.max(f32::EPSILON))?;
        let alpha = self.fade_duration.map_or(1.0, |duration| (progress / duration).min(1.0));
        transaction.set_alpha(leash, alpha)?;
        transaction.show(leash)
    }
}

fn opening_task(request: &AnimationRequest, task_id: i32) -> Result<Option<Change>> {
    for index in 0..request.info.fields()?.change_count {
        let Some(change) = request.info.change(index)? else { continue; };
        if matches!(change.mode, 1 | 3) && change.task.as_ref().is_some_and(|task| task.task_id() == task_id) {
            if request.info.is_independent(index)? { return Ok(Some(change)); }
        }
    }
    Ok(None)
}

fn root_offset(request: &AnimationRequest, display: i32) -> Result<[i32; 2]> {
    for index in 0..request.info.fields()?.root_count {
        if let Some(root) = request.info.root(index)? {
            if root.display_id == display { return Ok(root.offset); }
        }
    }
    Err(native_throwable_sdk::null_pointer_failure())
}

fn complete_shell(peer: &SpIBinder) -> Result<()> {
    match playback::send_completion(peer, None, None) {
        Ok(()) => Ok(()),
        Err(error) if error.remote_exception => Ok(()),
        Err(error) => Err(error.failure),
    }
}

fn retire_unplayed(request: &AnimationRequest) -> Result<()> {
    if request.merge_target.is_some() {
        return request.start.close().and(request.info.release_all_surfaces());
    }
    let applied = request.start.apply();
    let released = request.start.close().and(request.info.release_all_surfaces());
    applied.and(released).and(complete_shell(&request.finished))
}

fn runner_reference(runner: &Arc<AppLaunchAnimationRunner>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(runner.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::<AppLaunchAnimationRunner>::increment_strong_count(data.cast()) };
}

// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::<AppLaunchAnimationRunner>::from_raw(data.cast()) });
}

// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn cancelled(value: *const Reference) -> *mut c_void {
    crate::ffi::invoke(|| {
        let value = unsafe { value.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        unsafe { retain(value.as_ptr()) };
        let runner = unsafe { Arc::<AppLaunchAnimationRunner>::from_raw(value.as_ptr().cast()) };
        let Some(manager) = runner.manager.upgrade() else { return Ok(()); };
        let source = manager.activity.source().rooted_shared()?;
        let callback = runner.clone();
        Runnable::new(move || callback.cancel_and_complete()).post_async_to(&runner.handler, &source)
    })
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
