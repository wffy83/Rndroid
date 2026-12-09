// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual NORMAL-state property consumers used by StateManager.reapplyState.
//! The task count is read from the real group, never from detached pool slots.
use super::*;
use crate::quickstep::task_animation_manager::{RecentsAnimationController, RecentsAnimationTargets};
use native_systemui_shared::thumbnail_data::ThumbnailData;
use native_task_snapshot_sdk::TaskSnapshot;

impl RecentsView {
    pub(crate) unsafe fn set_recents_animation_targets(&self, view: &View,
        controller: &Arc<RecentsAnimationController>, targets: &Arc<RecentsAnimationTargets>,
        foreground_task: Option<i32>)
        -> Result<(), CallbackFailure> {
        let task = targets.closing_task(foreground_task).and_then(|target| target.task.as_ref()
            .map(|info| (target.task_id, info.user_id())));
        let mut running_card = -1;
        if let Some(task) = task {
            self.for_each_task_view(view, |card, _| {
                if card.task_identity().contains(&Some(task)) { running_card = card.view_id(); }
                Ok(())
            })?;
        }
        self.running_animation_task.set(task);
        self.running_task_id.set(running_card);
        self.recents_animation_controller.replace(Some(controller.clone()));
        self.remote_target_handles.replace(Some(targets.clone()));
        if self.orientation()?.set_gesture_active(true)? {
            unsafe { self.update_orientation_handler(view, false) }?;
        }
        unsafe { self.reload_if_needed(view) }
    }

    pub(crate) unsafe fn save_animation_snapshots(&self, view: &View,
        snapshots: &[(i32, TaskSnapshot)]) -> Result<(), CallbackFailure> {
        if snapshots.is_empty() { return Ok(()); }
        let cache = self.current_model()?.thumbnail_cache()?;
        for (id, snapshot) in snapshots {
            let thumbnail = Arc::new(ThumbnailData::from_snapshot(snapshot.clone())?);
            cache.update_task_snapshot(*id, &thumbnail)?;
            unsafe { self.apply_thumbnail_update(view, *id, &thumbnail) }?;
        }
        Ok(())
    }

    pub(crate) unsafe fn on_recents_animation_complete(&self, view: &View) -> Result<(), CallbackFailure> {
        self.recents_animation_controller.take();
        self.remote_target_handles.take();
        self.running_animation_task.set(None);
        self.running_task_id.set(-1);
        let live_task = self.cancel_live_task_launch();
        let callbacks = self.execute_side_task_launch_callback();
        let orientation = (|| {
            if self.orientation()?.set_gesture_active(false)? {
                unsafe { self.update_orientation_handler(view, false) }?;
            }
            Ok(())
        })();
        live_task.and(callbacks).and(orientation).and(unsafe { self.load_visible_thumbnails(view, true) })
    }

    fn owns_recents_animation(&self, expected: &Arc<RecentsAnimationController>) -> bool {
        self.recents_animation_controller.borrow().as_ref()
            .is_some_and(|controller| Arc::ptr_eq(controller, expected))
    }

    pub(crate) fn cancel_launcher_transition(&self, generation: i32)
        -> Result<(), CallbackFailure> {
        self.activity()?.state_manager()?.cancel_recents_state_transition(generation)
    }

    pub(crate) unsafe fn cancel_bound_recents_animation(&self, view: &View,
        controller: &Arc<RecentsAnimationController>, snapshots: &[(i32, TaskSnapshot)])
        -> Result<(), CallbackFailure> {
        if !self.owns_recents_animation(controller) { return Ok(()); }
        let saved = unsafe { self.save_animation_snapshots(view, snapshots) };
        saved.and(unsafe { self.on_recents_animation_complete(view) })
    }

    pub(crate) unsafe fn finish_atomic_recents_animation(&self, view: &View,
        controller: &Arc<RecentsAnimationController>, targets: &RecentsAnimationTargets, to_home: bool)
        -> Result<(), CallbackFailure> {
        if !self.owns_recents_animation(controller) { return Ok(()); }
        let captured = (|| {
            if !to_home { return Ok(()); }
            for target in targets.apps.iter().filter(|target| target.mode == 1 && target.task_id != -1) {
                if let Some(snapshot) = controller.screenshot_task(target.task_id)? {
                    unsafe { self.save_animation_snapshots(view, &[(target.task_id, snapshot)]) }?;
                }
            }
            Ok(())
        })();
        captured.and(unsafe { self.on_recents_animation_complete(view) })
    }
    /// Original plain boolean member assignment; no animation or task operation.
    pub fn set_swipe_down_should_launch_app(&self,value:bool){self.swipe_down_should_launch_app.set(value);}
    /// Same original PagedOrientationHandler member, without another profile query.
    pub fn get_paged_orientation_handler(&self)->crate::quickstep::util::recents_oriented_state::Handler{
        self.orientation_handler.get()
    }
    /// Original screen-off two-argument overload defaults shouldPip to true.
    pub unsafe fn finish_recents_animation(&self, view: &View, to_recents: bool,
        on_finish: Option<&crate::util::looper_executor::Runnable>) -> Result<(), CallbackFailure> {
        unsafe { self.finish_recents_animation_with_pip(view, to_recents, true, on_finish) }
    }
    pub(super) unsafe fn finish_recents_animation_with_pip(&self, view: &View, to_recents: bool, should_pip: bool,
        on_finish: Option<&crate::util::looper_executor::Runnable>) -> Result<(), CallbackFailure> {
        // Original cleanupRemoteTargets happens BEFORE the controller read.
        // Drop after the short member loan; never cancel another queued owner.
        let previous = self.remote_target_handles.borrow_mut().take();
        drop(previous);
        let controller = self.recents_animation_controller.borrow().clone();
        let Some(controller) = controller else {
            if let Some(on_finish) = on_finish { on_finish.run()?; }
            return Ok(());
        };
        let finished = controller.finish_from_view(to_recents, to_recents && should_pip);
        let cleaned = if self.owns_recents_animation(&controller) {
            unsafe { self.on_recents_animation_complete(view) }
        } else { Ok(()) };
        finished.and(cleaned).and(on_finish.map_or(Ok(()), |finished| finished.run()))
    }
    pub fn set_recents_scale(&self, view: &View, scale: f32) -> Result<(), CallbackFailure> {
        view.set_scale_x(scale)?;
        view.set_scale_y(scale)?;
        self.start_push_distance.set(None);
        self.end_push_distance.set(None);
        // Original remote-target handle array remains null on cold Home.
        self.set_task_secondary_translation(view, self.task_secondary_translation.get())?;
        self.for_each_task_view(view, |task, child| task.update_snapshot_radius(child, scale))?;
        self.update_page_offsets(view)
    }
    pub fn set_adjacent_page_horizontal_offset(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        if self.adjacent_horizontal_offset.get() != value {
            self.adjacent_horizontal_offset.set(value);
            self.update_page_offsets(view)?;
        }
        Ok(())
    }
    pub fn set_task_secondary_translation(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.task_secondary_translation.set(value);
        self.for_each_task_view(view, |task, child| {
            task.set_secondary_resistance(child, self.orientation_handler.get(), value)
        })?;
        // Original runActionOnRemoteHandles performs no callback for null.
        Ok(())
    }
    pub fn set_recents_grid_progress(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.grid_progress.set(value);
        let scale = view.scale_x()?;
        self.for_each_task_view(view, |task, child| task.set_grid_progress(child, scale, value))?;
        self.with_clear_all(view, |clear| {
            clear.fields().set_grid_progress(clear.view(), value)
        })
    }
    pub unsafe fn set_task_thumbnail_splash_alpha(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        if self.task_view_count(view)? == 0 { return Ok(()); }
        self.thumbnail_splash_alpha.set(value);
        unsafe { self.for_each_task_view(view, |task, child| task.set_task_thumbnail_splash_alpha(child, value)) }
    }
    pub fn set_fullscreen_progress(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.fullscreen_progress.set(value);
        if self.task_view_count(view)? != 0 {
            let scale = view.scale_x()?;
            let animate_icons = self.activity()?.state_manager()?.state()
                != crate::launcher_state::LauncherState::BackgroundApp;
            self.for_each_task_view(view, |task, child| {
                task.set_fullscreen_progress(child, scale, value, animate_icons)
            })?;
        }
        self.with_clear_all(view, |clear| {
            clear.fields().set_fullscreen_progress(clear.view(), value)
        })?;
        let alpha = crate::utilities::Utilities::map_to_range(value, 0.0, 0.1, 1.0, 0.0, |progress| progress);
        self.actions(view).with_fields(|actions, _actions_view| actions.set_fullscreen_alpha(alpha))
    }
    pub fn set_clear_all_visibility_alpha(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.with_clear_all(view, |clear| {
            clear.fields().set_visibility_alpha(clear.view(), value)
        })
    }
    pub fn set_actions_visibility_alpha(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.actions(view).with_fields(|actions, _actions_view| actions.set_visibility_alpha(value))
    }
}
