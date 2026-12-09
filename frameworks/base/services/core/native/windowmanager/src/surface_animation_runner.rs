// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SurfaceAnimationRunner, on the existing SurfaceAnimationThread.
use native_framework::native_animation_handler::{AnimationFrameCallback, AnimationHandler};
use native_framework::native_choreographer::{Choreographer, FrameCallback, RunnableCallback};
use native_framework::native_choreographer_client::Choreographer as ChoreographerReference;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use native_framework::native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
use crate::native_animation_thread::AnimationThread;
use native_framework::native_application_abi::SourceLease;
use native_monitor_client::Monitor;
use crate::native_power::PowerManagerInternal;
use crate::native_surface_animation_thread::SurfaceAnimationThread;
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::RustThreadPool as ThreadPool;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::FixedThreadPool as ThreadPool;
use std::error::Error;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};
use crate::window_manager::display_area::PendingTransactionLease;
use crate::window_manager::surface_animator::RunningAnimationOwner;
use crate::window_manager::window_animation_spec::AnimationSpec;

type Finish = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;
struct RunningAnimation {
    spec: AnimationSpec,
    leash: Arc<SurfaceControl>,
    finish: Finish,
    owner: RunningAnimationOwner,
    animator: Mutex<Option<Arc<ValueAnimator>>>,
    cancelled: AtomicBool,
}
pub(in crate::window_manager) struct SurfaceAnimationRunner {
    lock: Monitor,
    cancel_lock: Monitor,
    edge_extension_lock: Monitor,
    choreographer: Mutex<Option<Arc<Choreographer>>>,
    animation_thread_handler: Handler,
    surface_animation_handler: Handler,
    apply_transaction_runnable: RunnableCallback,
    start_animations_callback: FrameCallback,
    animation_handler: Mutex<Option<Arc<AnimationHandler>>>,
    frame_transaction: Arc<Mutex<Option<Transaction>>>,
    power_manager_internal: Mutex<Option<Arc<PowerManagerInternal>>>,
    apply_scheduled: AtomicBool,
    #[allow(dead_code)] // Actual edge-extension preparation alone submits work.
    edge_extension_executor: ThreadPool,
    pending_animations: Mutex<Vec<Arc<RunningAnimation>>>,
    pre_processing_animations: Mutex<Vec<Arc<RunningAnimation>>>,
    running_animations: Mutex<Vec<Arc<RunningAnimation>>>,
    animation_start_deferred: AtomicBool,
    edge_extensions: Mutex<Vec<(Option<Arc<SurfaceControl>>, Vec<Arc<SurfaceControl>>)>>,
}
struct RunningListeners { runner: Weak<SurfaceAnimationRunner>, running: Weak<RunningAnimation> }
impl RunningListeners {
    fn same(&self) -> Result<(Arc<SurfaceAnimationRunner>, Arc<RunningAnimation>), CallbackFailure> {
        Ok((self.runner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            self.running.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
}
impl AnimatorUpdateListener for RunningListeners {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let (runner, running) = self.same()?;
        {
            let _cancel = runner.cancel_lock.enter();
            if !running.cancelled.load(Ordering::Relaxed) {
                let duration = animator.duration();
                let time = animator.get_current_play_time().min(duration);
                let mut transaction = runner.frame_transaction()?;
                running.spec.apply(transaction.transaction(), &running.leash, time)?;
            }
        }
        runner.schedule_apply_transaction(&running)
    }
}
impl AnimatorListener for RunningListeners {
    fn on_start(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let (runner, running) = self.same()?;
        let _cancel = runner.cancel_lock.enter();
        if !running.cancelled.load(Ordering::Relaxed) {
            runner.frame_transaction()?.transaction().set_alpha(&running.leash, 1.0)?;
        }
        Ok(())
    }
    fn on_cancel(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_end(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let (runner, running) = self.same()?;
        let _lock = runner.lock.enter();
        drop(remove(&runner.running_animations, &running.leash));
        let _cancel = runner.cancel_lock.enter();
        if !running.cancelled.load(Ordering::Relaxed) {
            let _roots = running.owner.call_roots(runner.clone())?;
            let finish = running.finish.clone();
            post(&runner.animation_thread_handler, move ||
                finish())?;
        }
        Ok(())
    }
}
fn remove(map: &Mutex<Vec<Arc<RunningAnimation>>>, leash: &Arc<SurfaceControl>)
    -> Option<Arc<RunningAnimation>> {
    let mut entries = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    entries.iter().position(|entry| Arc::ptr_eq(&entry.leash, leash)).map(|index| entries.remove(index))
}
fn insert(map: &Mutex<Vec<Arc<RunningAnimation>>>, running: Arc<RunningAnimation>) {
    let hash = running.leash.identity_hash_code();
    let mut entries = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(index) = entries.iter().position(|entry| Arc::ptr_eq(&entry.leash, &running.leash)) {
        let retired = std::mem::replace(&mut entries[index], running);
        drop(entries); drop(retired);
    } else {
        let index = entries.iter().position(|entry| entry.leash.identity_hash_code() > hash)
            .unwrap_or(entries.len());
        entries.insert(index, running);
    }
}
fn post(handler: &Handler, call: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
    -> Result<(), CallbackFailure> {
    match HandlerExecutor::new(handler).execute_fallible(call) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Handler.post(false), not Executor rejection.
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
impl SurfaceAnimationRunner {
    fn choreographer(&self) -> Result<Arc<Choreographer>, CallbackFailure> {
        self.choreographer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn frame_transaction(&self) -> Result<PendingTransactionLease, CallbackFailure> {
        PendingTransactionLease::new(self.frame_transaction.clone()).map_err(crate::window_manager::display_area::ordering_failure)
    }
    pub(in crate::window_manager) fn defer_starting_animations(&self) {
        let _lock = self.lock.enter();
        self.animation_start_deferred.store(true, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn continue_starting_animations(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.animation_start_deferred.store(false, Ordering::Relaxed);
        if !self.pending_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
            && self.pre_processing_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            self.post_start_callback()?;
        }
        Ok(())
    }
    fn post_start_callback(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let pending = self.pending_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut roots = Vec::new();
        for running in pending { roots.push(running.owner.call_roots(self.clone())?); }
        let source = SourceLease::Rust(Arc::new((self.clone(), roots)));
        self.choreographer()?.post_frame_callback_with_source(&self.start_animations_callback, &source)
    }
    pub(in crate::window_manager) fn start_animation(self: &Arc<Self>, spec: AnimationSpec,
        leash: Arc<SurfaceControl>, transaction: &mut Transaction, finish: Finish, owner: RunningAnimationOwner)
        -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let running = Arc::new(RunningAnimation { spec, leash, finish, owner,
            animator: Mutex::new(None), cancelled: AtomicBool::new(false) });
        if running.spec.has_extension() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "actual edge-extension capture/preparation is not paired"));
        }
        insert(&self.pending_animations, running.clone());
        if !self.animation_start_deferred.load(Ordering::Relaxed)
            && self.pre_processing_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            self.post_start_callback()?;
        }
        running.spec.apply(transaction, &running.leash, 0)
    }
    pub(in crate::window_manager) fn on_animation_cancelled(self: &Arc<Self>, leash: Option<&SurfaceControl>)
        -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let same = |map: &Mutex<Vec<Arc<RunningAnimation>>>| {
            map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|entry| leash.map_or(false, |leash|
                    std::ptr::eq(entry.leash.as_ref(), leash))).map(|entry| entry.leash.clone())
        };
        for map in [&self.pending_animations, &self.pre_processing_animations] {
            if let Some(leash) = same(map) { drop(remove(map, &leash)); return Ok(()); }
        }
        let Some(leash) = same(&self.running_animations) else { return Ok(()); };
        let running = remove(&self.running_animations, &leash).expect("same ArrayMap entry");
        { let _cancel = self.cancel_lock.enter(); running.cancelled.store(true, Ordering::Relaxed); }
        let _roots = running.owner.call_roots(self.clone())?;
        let runner = self.clone();
        post(&self.surface_animation_handler, move || {
            let animator = running.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            animator.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cancel()?;
            runner.apply_transaction()
        })
    }
    fn start_animations(self: &Arc<Self>, _frame_time_nanos: i64) -> Result<(), CallbackFailure> {
        {
            let _lock = self.lock.enter();
            if !self.pre_processing_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
                return Ok(());
            }
            let count = self.pending_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let running = self.pending_animations.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                self.start_animation_locked(running)?;
            }
            let retired = std::mem::take(&mut *self.pending_animations.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner));
            drop(retired);
        }
        let power = self.power_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        power.ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_power_boost(0, 0)
    }
    fn start_animation_locked(self: &Arc<Self>, running: Arc<RunningAnimation>) -> Result<(), CallbackFailure> {
        let animator = ValueAnimator::of_float_pair(0.0, 1.0);
        let handler = self.animation_handler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        animator.set_animation_handler(handler);
        animator.override_duration_scale(1.0);
        animator.set_duration(running.spec.duration())?;
        let listeners = Arc::new(RunningListeners { runner: Arc::downgrade(self), running: Arc::downgrade(&running) });
        animator.add_update_listener(listeners.clone());
        animator.add_listener(listeners);
        *running.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(animator.clone());
        insert(&self.running_animations, running.clone());
        let source = SourceLease::Rust(Arc::new((running.owner.call_roots(self.clone())?, running.clone())));
        animator.start(&source)?;
        let choreographer = self.choreographer()?;
        if running.spec.can_skip_first_frame() {
            animator.set_current_play_time(choreographer.frame_interval_nanos() / 1_000_000)?;
        }
        animator.do_animation_frame(choreographer.frame_time_nanos()? / 1_000_000)?;
        Ok(())
    }
    fn schedule_apply_transaction(self: &Arc<Self>, running: &RunningAnimation) -> Result<(), CallbackFailure> {
        if !self.apply_scheduled.load(Ordering::Relaxed) {
            let source = SourceLease::Rust(running.owner.call_roots(self.clone())?);
            self.choreographer()?.post_callback_with_source(3, &self.apply_transaction_runnable, &source)?;
            self.apply_scheduled.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
    fn apply_transaction(&self) -> Result<(), CallbackFailure> {
        let mut transaction = self.frame_transaction()?;
        transaction.transaction().set_animation_transaction();
        transaction.transaction().set_frame_timeline_vsync(self.choreographer()?.vsync_id());
        transaction.transaction().apply();
        self.apply_scheduled.store(false, Ordering::Relaxed);
        Ok(())
    }
    pub(in crate::window_manager) fn on_animation_leash_lost(&self, leash: Option<&Arc<SurfaceControl>>,
        transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let _edge = self.edge_extension_lock.enter();
        let matches = |key: &Option<Arc<SurfaceControl>>| match (key.as_ref(), leash) {
            (Some(key), Some(leash)) => Arc::ptr_eq(key, leash), (None, None) => true, _ => false };
        let present = self.edge_extensions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|(key, _)| matches(key));
        if !present { return Ok(()); }
        let mut index = 0;
        loop {
            let extension = self.edge_extensions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|(key, _)| matches(key)).expect("same original edge map").1.get(index).cloned();
            let Some(extension) = extension else { break; };
            transaction.remove(&extension)?; index += 1;
        }
        let retired = {
            let mut entries = self.edge_extensions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| matches(key)).map(|index| entries.remove(index))
        };
        drop(retired); Ok(())
    }
    pub(in crate::window_manager) fn new(frame_transaction: Transaction,
        power_manager_internal: Option<Arc<PowerManagerInternal>>) -> Result<Arc<Self>, Box<dyn Error + Send + Sync>> {
        let runner = Arc::new_cyclic(|weak: &Weak<Self>| {
            let apply = weak.clone(); let start = weak.clone();
            Self {
                lock: Monitor::new(), cancel_lock: Monitor::new(), edge_extension_lock: Monitor::new(),
                choreographer: Mutex::new(None),
                animation_thread_handler: AnimationThread::process_shared().expect("existing AnimationThread").handler(),
                surface_animation_handler: SurfaceAnimationThread::process_shared().expect("existing SurfaceAnimationThread").handler(),
                apply_transaction_runnable: RunnableCallback::new(move ||
                    apply.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.apply_transaction()),
                start_animations_callback: FrameCallback::new(move |time|
                    start.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.start_animations(time)),
                animation_handler: Mutex::new(None), frame_transaction: Arc::new(Mutex::new(None)),
                power_manager_internal: Mutex::new(None), apply_scheduled: AtomicBool::new(false),
                #[cfg(native_services_image)]
                edge_extension_executor: ThreadPool::lbq_with_default_factory(2, 2, 0)
                    .expect("original fixed size"),
                #[cfg(not(native_services_image))]
                edge_extension_executor: unsafe { ThreadPool::new(2) }.expect("original fixed size"),
                pending_animations: Mutex::new(Vec::new()), pre_processing_animations: Mutex::new(Vec::new()),
                running_animations: Mutex::new(Vec::new()), animation_start_deferred: AtomicBool::new(false),
                edge_extensions: Mutex::new(Vec::new()),
            }
        });
        let capture = runner.clone();
        let _completed = runner.surface_animation_handler.run_with_scissors(move || {
            let choreographer = Choreographer::get_sf_instance()?;
            *capture.choreographer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(choreographer);
            Ok(())
        }, 0)?;
        *runner.frame_transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(frame_transaction);
        let handler = AnimationHandler::new()?;
        *runner.animation_handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handler.clone());
        let captured = runner.choreographer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|choreographer| unsafe {
                ChoreographerReference::from_owned_reference(choreographer.as_reference()) });
        handler.set_sf_vsync_provider(captured.as_ref());
        *runner.power_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = power_manager_internal;
        Ok(runner)
    }
}
