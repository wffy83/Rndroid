// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The `new WindowAnimator(this)` constructor slot before RootWindowContainer. This owner
//! is not marked ready or allowed to schedule frames until its Root/animation consumers exist.

use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::root_window_container::report_caught_runtime_exception;
use native_framework::native_choreographer_client::{Choreographer, FrameCallback};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_surface_control_client::Transaction;
use std::error::Error;
use std::io;
use std::any::Any;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

type AnyError = Box<dyn Error + Send + Sync>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[allow(dead_code)]
struct AnimatorState {
    // `mContext` and `mPolicy` are the same WMS fields, reached through `service`.
    transaction: Transaction,
    choreographer: Option<Arc<Choreographer>>,
    animation_frame_callback: Arc<FrameCallback>,
    last_root_animating: bool,
    running_expensive_animations: bool,
    current_time: i64,
    bulk_update_params: i32,
    last_window_freeze_source: Option<Arc<dyn Any + Send + Sync>>,
    initialized: bool,
    animation_frame_callback_scheduled: bool,
    notify_when_no_animation: bool,
    after_prepare_surfaces_runnables:
        Vec<Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>>,
    in_execute_after_prepare_surfaces_runnables: bool,
}

/// The original WMS-owned WindowAnimator identity. Its callback and transaction are retained
/// before Root construction; no animation is scheduled by this constructor.
#[allow(dead_code)]
pub(in crate::window_manager) struct WindowAnimator {
    service: Weak<WindowManagerService>,
    state: Mutex<AnimatorState>,
}

impl WindowAnimator {
    pub(in crate::window_manager) fn add_after_prepare_surfaces_runnable(&self,
        callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        let execute = {
            let mut state = lock(&self.state);
            if state.in_execute_after_prepare_surfaces_runnables { true }
            else { state.after_prepare_surfaces_runnables.push(callback.clone()); false }
        };
        // Original reentrant additions run immediately, outside the private field
        // guard, on the current WMS/animation caller rather than another queue.
        if execute { callback() } else { self.schedule_animation() }
    }
    pub(in crate::window_manager) fn set_last_window_freeze_source(&self,
        window: crate::window_manager::window_state::WindowStateReference) {
        let source: Arc<dyn Any + Send + Sync> = Arc::new(window);
        let previous = std::mem::replace(&mut lock(&self.state).last_window_freeze_source, Some(source));
        drop(previous);
    }
    pub(in crate::window_manager) fn execute_after_prepare_surfaces_runnables(&self) -> Result<(), CallbackFailure> {
        let size = {
            let mut state = lock(&self.state);
            if state.in_execute_after_prepare_surfaces_runnables { return Ok(()); }
            state.in_execute_after_prepare_surfaces_runnables = true;
            state.after_prepare_surfaces_runnables.len()
        };
        for index in 0..size {
            let callback = Arc::clone(&lock(&self.state).after_prepare_surfaces_runnables[index]);
            callback()?;
        }
        let retired = {
            let mut state = lock(&self.state);
            let retired = std::mem::take(&mut state.after_prepare_surfaces_runnables);
            state.in_execute_after_prepare_surfaces_runnables = false;
            retired
        };
        drop(retired);
        Ok(())
    }
    /// displayReady marks this same animator initialized under WMS.mGlobalLock.
    pub(in crate::window_manager) fn ready(&self) {
        lock(&self.state).initialized = true;
    }

    /// WindowAnimator.scheduleAnimation sets the retained flag before posting this same
    /// FrameCallback to its AnimationThread Choreographer. The state lock is released across
    /// the post because a callback may reenter the WMS global monitor.
    #[allow(dead_code)] // Connected only with the real WindowContainer/Root animate consumers.
    pub(in crate::window_manager) fn schedule_animation(&self) -> Result<(), CallbackFailure> {
        let (choreographer, callback) = {
            let mut state = lock(&self.state);
            if state.animation_frame_callback_scheduled { return Ok(()); }
            state.animation_frame_callback_scheduled = true;
            (state.choreographer.as_ref().cloned(), Arc::clone(&state.animation_frame_callback))
        };
        choreographer.ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WindowAnimator mChoreographer is null after runWithScissors")))?
            .post_frame_callback(&callback)
    }

    /// The original cancel branch clears the flag before removing the same callback object.
    #[allow(dead_code)] // WindowAnimator.animate's cancel slot remains gated with Root layout.
    pub(in crate::window_manager) fn cancel_animation(&self) -> Result<(), CallbackFailure> {
        let (choreographer, callback) = {
            let mut state = lock(&self.state);
            if !state.animation_frame_callback_scheduled { return Ok(()); }
            state.animation_frame_callback_scheduled = false;
            (state.choreographer.as_ref().cloned(), Arc::clone(&state.animation_frame_callback))
        };
        choreographer.ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WindowAnimator mChoreographer is null after runWithScissors")))?
            .remove_frame_callback(&callback)
    }

    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        animation_handler: &Handler,
    ) -> Result<Arc<Self>, AnyError> {
        // Java calls mTransactionFactory.get() before crossing to AnimationThread.
        let transaction = Transaction::new();
        let acquired = Arc::new(Mutex::new(None));
        let result_slot = Arc::clone(&acquired);
        // Handler.runWithScissors(..., 0) synchronously creates/gets the SF-source
        // Choreographer on the existing AnimationThread Looper. A rejected post leaves
        // Java mChoreographer null because the constructor ignores the boolean result.
        let _completed = animation_handler.run_with_scissors(
            move || {
                *lock(&result_slot) = Some(Arc::new(Choreographer::get_sf_instance()?));
                Ok(())
            },
            0,
        )?;
        let choreographer = lock(&acquired).take();
        let service = Arc::downgrade(service);
        Ok(Arc::new_cyclic(move |weak: &Weak<Self>| {
            let callback_owner = weak.clone();
            let animation_frame_callback = Arc::new(FrameCallback::new(move |frame_time_ns| {
                callback_owner
                    .upgrade()
                    .ok_or_else(|| {
                        CallbackFailure::new(io::Error::new(
                            io::ErrorKind::Other,
                            "WindowAnimator released before its posted frame callback",
                        ))
                    })?
                    .on_frame(frame_time_ns)
            }));
            Self {
                service,
                state: Mutex::new(AnimatorState {
                    transaction,
                    choreographer,
                    animation_frame_callback,
                    last_root_animating: false,
                    running_expensive_animations: false,
                    current_time: 0,
                    bulk_update_params: 0,
                    last_window_freeze_source: None,
                    initialized: false,
                    animation_frame_callback_scheduled: false,
                    notify_when_no_animation: false,
                    after_prepare_surfaces_runnables: Vec::new(),
                    in_execute_after_prepare_surfaces_runnables: false,
                }),
            }
        }))
    }

    fn on_frame(&self, frame_time_ns: i64) -> Result<(), CallbackFailure> {
        // The callback enters WMS.mGlobalLock; the original empty first-frame path retains
        // the same AnimationThread callback and global Surface transaction.
        let service = self.service.upgrade().ok_or_else(|| {
            CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "WindowAnimator frame without its WMS",
            ))
        })?;
        let global_lock = service.global_lock_for_animator()?;
        global_lock.with_lock(|| {
            let initialized = {
                let mut state = lock(&self.state);
                state.animation_frame_callback_scheduled = false;
                state.initialized
            };
            if !initialized { return Ok(()); }
            self.schedule_animation()?;
            {
                let mut state = lock(&self.state);
                state.current_time = frame_time_ns / 1_000_000;
                state.bulk_update_params = 0;
            }
            let root = service.root_for_animator().map_err(as_callback_failure)?;
            root.set_orientation_change_complete_for_animator();
            native_framework::native_surface_control_client::open_transaction();
            let animated = (|| -> Result<(), CallbackFailure> {
                root.animate_initial_empty_tree().map_err(|error| error.into_callback_failure())?;
                if service.accessibility_has_display_magnifiers()
                    .map_err(as_callback_failure)? {
                    return Err(as_callback_failure(
                        "WindowAnimator accessibility magnification callback is unfinished".into()));
                }
                self.cancel_animation()?;
                Ok(())
            })();
            // Unlike Root placement, WindowAnimator has no `finally`: a non-RuntimeException
            // (or a failure while reporting a caught one) leaves before merge/close.
            if let Err(error) = animated { report_caught_runtime_exception(error)?; }
            let (pending, wallpaper_pending) = root.pending_layout_changes_for_animator()
                .map_err(as_callback_failure)?;
            let (bulk, freeze_source) = {
                let mut state = lock(&self.state);
                if wallpaper_pending { state.bulk_update_params |= 2; }
                (state.bulk_update_params, state.last_window_freeze_source.clone())
            };
            let do_request = (bulk != 0 || root.orientation_change_complete_for_animator())
                && root.copy_anim_to_layout_params(bulk, freeze_source,
                    service.windows_freezing_screen_for_animator());
            if pending || do_request { service.request_traversal_for_animator()?; }
            {
                let mut state = lock(&self.state);
                if state.last_root_animating || state.running_expensive_animations {
                    return Err(as_callback_failure(
                        "WindowAnimator active animation transition is unfinished".into()));
                }
                native_framework::native_surface_control_client::merge_to_global_transaction(&mut state.transaction)
                    .map_err(|error| as_callback_failure(error.to_string()))?;
            }
            native_framework::native_surface_control_client::close_transaction()
                .map_err(|error| as_callback_failure(error.to_string()))?;
            service.placement_atm().map_err(as_callback_failure)?
                .dispatch_task_organizer_pending_events()?;
            self.execute_after_prepare_surfaces_runnables()?;
            // Before ready(), `animate` returns immediately. The notify branch remains
            // disabled until its later consumer sets mNotifyWhenNoAnimation.
            Ok(())
        })
    }
}

fn as_callback_failure(error: String) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error))
}
