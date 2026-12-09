// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SurfaceAnimator for Task transitions and WindowToken fades. The container
//! keeps its own inherited WindowContainerState/SurfaceAnimatorState.
use crate::window_manager::display_area::{AreaParent, DisplayAreaObject, SurfaceAnimationAdapter,
    AnimationFinishedCallback, AnimationCancelledCallback, PendingTransactionLease, TaskDisplayAreaTask,
    WindowContainerState};
use crate::window_manager::surface_animation_runner::SurfaceAnimationRunner;
use crate::window_manager::task::Task;
use crate::window_manager::window_token::WindowToken;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::{Arc, Mutex};

pub(in crate::window_manager) struct BackgroundClear {
    area: std::sync::Weak<crate::window_manager::display_area::TaskDisplayArea>,
    calls: std::sync::atomic::AtomicI32,
}
impl BackgroundClear {
    pub(in crate::window_manager) fn new(area: &Arc<crate::window_manager::display_area::TaskDisplayArea>) -> Arc<Self> {
        Arc::new(Self { area: Arc::downgrade(area), calls: std::sync::atomic::AtomicI32::new(0) })
    }
    fn clear_once(&self) -> Result<(), CallbackFailure> {
        if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            self.area.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .clear_animation_background_color()?;
        }
        Ok(())
    }
}
impl AnimationFinishedCallback for BackgroundClear {
    fn on_animation_finished(&self, _kind: i32, _animation: &dyn SurfaceAnimationAdapter)
        -> Result<(), CallbackFailure> { self.clear_once() }
}
impl AnimationCancelledCallback for BackgroundClear {
    fn run(&self) -> Result<(), CallbackFailure> { self.clear_once() }
}

pub(super) fn attach_animation_leash(transaction: &mut Transaction, leash: &SurfaceControl,
    surface: &SurfaceControl, size: [i32; 2], hidden: bool) -> Result<(), CallbackFailure> {
    transaction.set_window_crop(leash, size[0], size[1])?;
    transaction.set_position(leash, 0.0, 0.0)?;
    transaction.show(leash)?;
    transaction.set_alpha(leash, if hidden { 0.0 } else { 1.0 })?;
    transaction.reparent(surface, leash)?;
    Ok(())
}

#[derive(Clone)]
pub(in crate::window_manager) struct AnimationOwner {
    container: AnimatableContainer,
    _ancestors: Vec<Arc<dyn DisplayAreaObject>>,
    _display: Option<Arc<crate::window_manager::display_content::DisplayContent>>,
}
#[derive(Clone)]
enum AnimatableContainer {
    Task(Arc<Task>),
    Token(Arc<WindowToken>),
}
pub(in crate::window_manager) struct AnimationCallRoots {
    _owner: RunningAnimationOwner,
    _runner: Arc<SurfaceAnimationRunner>,
    _service: Arc<WindowManagerService>,
    _root: Arc<crate::window_manager::root_window_container::RootWindowContainer>,
}
/// Accepted work keeps its original container and hierarchy alive through the
/// last runner callback. The adapter itself holds only an inward owner edge.
#[derive(Clone)]
pub(in crate::window_manager) enum RunningAnimationOwner {
    Container(AnimationOwner),
    Window(crate::window_manager::window_state::WindowStateReference),
    Dimmer {
        _host: crate::window_manager::dimmer::DimHost,
        service: std::sync::Weak<WindowManagerService>,
    },
}
impl RunningAnimationOwner {
    pub(in crate::window_manager) fn call_roots(&self, runner: Arc<SurfaceAnimationRunner>)
        -> Result<Arc<AnimationCallRoots>, CallbackFailure> {
        let service = match self {
            Self::Container(owner) => owner.service()?,
            Self::Window(window) => window.service_for_surface()?,
            Self::Dimmer { service, .. } => service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        };
        let root = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        Ok(Arc::new(AnimationCallRoots { _owner: self.clone(), _runner: runner, _service: service, _root: root }))
    }
}
impl AnimationOwner {
    pub(in crate::window_manager) fn new(task: Arc<Task>) -> Result<Self, CallbackFailure> {
        let display = task.display_for_app_animation()?;
        let parent = task.parent_for_ordering();
        Self::retain(AnimatableContainer::Task(task), display, parent)
    }
    pub(in crate::window_manager) fn for_token(token: Arc<WindowToken>) -> Result<Self, CallbackFailure> {
        let display = token.display()?;
        let parent = token.parent_for_ordering();
        Self::retain(AnimatableContainer::Token(token), display, parent)
    }
    fn retain(container: AnimatableContainer, display: Option<Arc<crate::window_manager::display_content::DisplayContent>>,
        mut parent: Option<AreaParent>) -> Result<Self, CallbackFailure> {
        let mut ancestors = Vec::new();
        while let Some(current) = parent {
            let Some(ancestor) = current.app_transition_target_parent()? else { break; };
            parent = ancestor.parent_for_ordering();
            ancestors.push(ancestor);
        }
        Ok(Self { container, _ancestors: ancestors, _display: display })
    }
    fn object(&self) -> &dyn DisplayAreaObject {
        match &self.container {
            AnimatableContainer::Task(task) => task.as_ref(),
            AnimatableContainer::Token(token) => token.as_ref(),
        }
    }
    fn service(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        match &self.container {
            AnimatableContainer::Task(task) => task.service_for_app_animation(),
            AnimatableContainer::Token(token) => token.service_for_window(),
        }
    }
    fn with_state<T>(&self, read: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        match &self.container {
            AnimatableContainer::Task(task) => task.with_app_animation_state(read),
            AnimatableContainer::Token(token) => token.fields(|state| read(&mut state.container)),
        }
    }
    fn restore_surface_position(&self, owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        match &self.container {
            AnimatableContainer::Task(task) => task.update_position_after_app_leash(owner, transaction),
            AnimatableContainer::Token(token) => token.update_surface_position_in(Some((owner, transaction))),
        }
    }
    fn parent_surface(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        match self.object().parent_for_ordering() {
            None => Ok(None),
            Some(parent) => parent.surface_for_child(),
        }
    }
    fn reassign_layer(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.object().parent_for_ordering() {
            match parent {
                AreaParent::DisplayContent(display) => display.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .assign_child_layers_for_display_area(transaction)?,
                _ => parent.app_transition_target_parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .assign_child_layers(transaction)?,
            }
        }
        Ok(())
    }
    fn leash_created(&self, transaction: &mut Transaction, passed: &Arc<Mutex<Option<Transaction>>>,
        leash: Arc<SurfaceControl>, surface: &SurfaceControl) -> Result<(), CallbackFailure> {
        self.with_state(|state| {
            state.invalidate_animation_layer(); state.set_current_animation_leash(leash);
        })?;
        self.reassign_layer(transaction)?;
        transaction.set_position(surface, 0.0, 0.0)?;
        let sync = self.with_state(|state| state.sync_transaction_reference())?.owner()?;
        if !Arc::ptr_eq(passed, &sync) {
            PendingTransactionLease::new(sync).map_err(crate::window_manager::display_area::ordering_failure)?
                .transaction().set_position(surface, 0.0, 0.0)?;
        }
        self.with_state(|state| state.commit_surface_position(0, 0))?;
        Ok(())
    }
    fn leash_lost(&self, owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        self.with_state(|state| state.invalidate_animation_layer())?;
        let leash = self.with_state(|state| state.current_animation_leash())?;
        self.service()?.surface_animation_runner_for_container()?
            .on_animation_leash_lost(leash.as_ref(), transaction)?;
        let retired = self.with_state(|state| {
            let retired = state.take_current_animation_leash(); state.set_needs_z_boost(false); retired
        })?;
        drop(retired);
        self.reassign_layer(transaction)?;
        self.restore_surface_position(owner, transaction)
    }
    fn remove_leash(&self, owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction,
        leash: &Arc<SurfaceControl>, destroy: bool)
        -> Result<bool, CallbackFailure> {
        let surface = self.object().surface_control();
        let parent = self.parent_surface()?;
        let current = self.with_state(|state| state.current_animation_leash())?;
        let reparent = surface.is_some() && current.as_ref().map_or(true, |value| Arc::ptr_eq(value, leash));
        let mut schedule = false;
        if reparent {
            if let (Some(surface), Some(parent)) = (surface.as_ref(), parent) {
                if surface.is_valid() && parent.is_valid() {
                    transaction.reparent(surface, &parent)?; schedule = true;
                }
            }
        }
        if destroy { transaction.remove(leash)?; schedule = true; }
        if reparent { self.leash_lost(owner, transaction)?; schedule = true; }
        Ok(schedule)
    }
    fn reset(&self, owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction, destroy: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let values = self.with_state(|state| state.animation_cancel_values())?;
        service.remove_animation_transfer(values.animation.as_ref());
        let retired = self.with_state(|state| state.reset_animation_fields())?;
        let (animation, finished, snapshot) = retired;
        drop(animation); drop(finished);
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, !destroy)?;
        }
        let leash = self.with_state(|state| state.take_animation_leash())?;
        let Some(leash) = leash else { return Ok(()); };
        let schedule = self.remove_leash(owner, transaction, &leash, destroy)?;
        self.with_state(|state| state.set_animation_finished(false))?;
        if schedule { service.schedule_animation_locked()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn cancel(&self, transaction_owner: Arc<Mutex<Option<Transaction>>>, restarting: bool)
        -> Result<(), CallbackFailure> {
        let values = self.with_state(|state| state.animation_cancel_values())?;
        {
            let mut transaction = PendingTransactionLease::new(transaction_owner.clone())
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.reset(&transaction_owner, transaction.transaction(), false)?;
        }
        // The Transaction is the same original FINAL owner member. Restore the
        // Rust loan before callbacks: a background clear/source can synchronously
        // obtain and mutate that same pending object. Re-loans below do not
        // re-evaluate getSync/getPending or substitute a newly selected owner.
        if let Some(animation) = values.animation.as_ref() {
            if !self.with_state(|state| state.animation_start_delayed())? {
                animation.on_animation_cancelled(values.leash.as_deref())?;
                if let Some(cancelled) = values.cancelled.as_ref() { cancelled.run()?; }
            }
            if !restarting {
                self.object().on_animation_finished(values.animation_type, Some(animation.as_ref()))?;
                if let Some(finished) = values.finished {
                    finished.on_animation_finished(values.animation_type, animation.as_ref())?;
                }
            }
        }
        if let Some(snapshot) = values.snapshot {
            let mut transaction = PendingTransactionLease::new(transaction_owner.clone())
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction.transaction(), false)?;
        }
        if let Some(leash) = values.leash {
            {
                let mut transaction = PendingTransactionLease::new(transaction_owner)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                transaction.transaction().remove(&leash)?;
            }
            self.service()?.schedule_animation_locked()?;
        }
        if !restarting {
            self.with_state(|state| state.set_animation_start_delayed(false))?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn start(&self, transaction_owner: Arc<Mutex<Option<Transaction>>>,
        animation: Arc<dyn SurfaceAnimationAdapter>, hidden: bool, kind: i32,
        finished: Option<Arc<dyn AnimationFinishedCallback>>,
        cancelled: Option<Arc<dyn AnimationCancelledCallback>>) -> Result<(), CallbackFailure> {
        self.cancel(transaction_owner.clone(), true)?;
        let retired = self.with_state(|state|
            state.begin_animation(kind, animation.clone(), finished, cancelled))?;
        drop(retired);
        let Some(surface) = self.object().surface_control() else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "WindowManager", "Unable to start animation, surface is null or no children.");
            let owner = self.with_state(|state| state.sync_transaction_reference())?.owner()?;
            self.cancel(owner, false)?;
            return self.service()?.schedule_animation_locked();
        };
        let mut lease = PendingTransactionLease::new(transaction_owner.clone())
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let transaction = lease.transaction();
        let leash = self.with_state(|state| state.take_freezer_leash())?;
        let (leash, created) = match leash {
            Some(leash) => (leash, false),
            None => {
                let service = self.service()?;
                // Task inherits makeSurface/makeChildSurface/getSession: the
                // current parent chain must reach DisplayContent, and supplies
                // that same session. A missing parent object throws before any
                // builder exists; a present parent's null Surface is legal.
                let mut parent = self.object().parent_for_ordering()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let display = loop {
                    if let AreaParent::DisplayContent(display) = parent {
                        break display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    }
                    parent = parent.app_transition_target_parent()?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                };
                let mut builder = display.make_policy_child_surface_builder(&service)
                    .map_err(|error| error.into_callback_failure())?;
                builder.set_parent_nullable(self.parent_surface()?).set_container_layer();
                let suffix = match &self.container {
                    AnimatableContainer::Task(task) => {
                        builder.set_task_id_metadata(task.task_id());
                        "app_transition"
                    }
                    AnimatableContainer::Token(_) => "token_transform",
                };
                let mut name = surface.description_utf16();
                name.extend(" - animation-leash of ".encode_utf16());
                name.extend(suffix.encode_utf16());
                builder.set_parent_nullable(self.parent_surface()?)
                    .set_name_utf16(&name).set_hidden(hidden).set_effect_layer()
                    .set_callsite("SurfaceAnimator.createAnimationLeash");
                let leash = builder.build().map_err(|error| error.into_callback_failure())?;
                attach_animation_leash(transaction, &leash, &surface, [surface.width(), surface.height()], hidden)?;
                (leash, true)
            }
        };
        self.with_state(|state| state.set_animator_leash(leash.clone()))?;
        if created { self.leash_created(transaction, &transaction_owner, leash.clone(), &surface)?; }
        // Task inherits onLeashAnimationStarting/shouldDeferAnimationFinish.
        // ActivityRecord's distinct bounds-layer/registry owner is not substituted.
        if self.with_state(|state| state.animation_start_delayed())? { return Ok(()); }
        let owner = self.clone();
        let actual_animation = animation.clone();
        let callback = Arc::new(move || {
            owner.finish(actual_animation.clone())
        });
        animation.start_local_animation(leash, transaction, callback)
    }
    fn finish(&self, animation: Arc<dyn SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            if service.take_animation_transfer_for_finish(&animation) {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "actual transferred SurfaceAnimator finish target is not paired"));
            }
            let values = self.with_state(|state| state.animation_cancel_values())?;
            if !values.animation.as_ref().map_or(false, |value| std::ptr::eq(
                Arc::as_ptr(value).cast::<()>(), Arc::as_ptr(&animation).cast::<()>())) { return Ok(()); }
            // Fade-out finishes on the runner but keeps its leash until the token is shown again.
            if animation.should_defer_animation_finish() { return Ok(()); }
            let owner = self.with_state(|state| state.sync_transaction_reference())?.owner()?;
            let mut transaction = PendingTransactionLease::new(owner.clone()).map_err(crate::window_manager::display_area::ordering_failure)?;
            self.reset(&owner, transaction.transaction(), true)?;
            // No short Transaction loan covers AR callbacks/placement. The
            // original same transaction is already restored into its owner.
            drop(transaction);
            self.object().on_animation_finished(values.animation_type, Some(animation.as_ref()))?;
            if let Some(finished) = values.finished {
                finished.on_animation_finished(values.animation_type, animation.as_ref())?;
            }
            self.with_state(|state| state.set_animation_finished(true))?;
            Ok(())
        })
    }
}
