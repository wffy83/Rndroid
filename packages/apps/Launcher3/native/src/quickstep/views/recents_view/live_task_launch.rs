// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Return from the live task card through the existing Recents animation controller.
use super::*;
use crate::{
    anim::pending_animation::{AnimationEvents, PendingAnimation},
    quickstep::views::task_view::TaskView,
    quickstep_transition_manager::{app_launch::TaskWindowFrame, LaunchCompleted},
    util::looper_executor::Runnable,
};
use native_transition_player_sdk::RemoteAnimationTarget;

type Controller = crate::quickstep::task_animation_manager::RecentsAnimationController;

impl RecentsView {
    pub(super) unsafe fn launch_live_task(
        &self,
        card: &View,
        task: &TaskView,
        completed: Option<LaunchCompleted>,
    ) -> Result<bool, CallbackFailure> {
        if self.live_task_launch.borrow().is_some() { return Ok(false); }
        let Some(task_id) = task.fullscreen_launch_task_id()? else { return Ok(false); };
        let activity = self.activity()?;
        let controller = self.recents_animation_controller.borrow().clone();
        let targets = self.remote_target_handles.borrow().clone();
        let (Some(controller), Some(targets)) = (controller, targets) else {
            return unsafe { task.launch_recents_task(card, &activity, completed) }.map(|launch| launch.is_some());
        };
        let target = targets.apps.iter().find(|target| target.task_id == task_id && target.mode == 1);
        let Some(target) = target else {
            return unsafe { task.launch_recents_task(card, &activity, completed) }.map(|launch| launch.is_some());
        };
        let leash = target.leash.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let destination = target.screen_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (thumbnail, radius) = task.fullscreen_launch_geometry(card)?;
        let offset = target_offset(target, destination);
        let frame = TaskWindowFrame::new(leash, thumbnail, destination, offset, radius, false)?;
        let animation = unsafe { frame.pending_animation() }?;
        unsafe { self.start_live_task_animation(&controller, frame, animation, completed) }?;
        Ok(true)
    }

    pub(super) unsafe fn launch_appeared_task(&self, view: &View, targets: &[RemoteAnimationTarget])
        -> Result<(), CallbackFailure> {
        if self.live_task_launch.borrow().is_some() { return Ok(()); }
        let controller = self.recents_animation_controller.borrow().clone();
        let Some(controller) = controller else { return Ok(()); };
        let task = {
            let pending = self.side_task_launch_callback.borrow();
            pending.as_ref().filter(|(_, launch)| launch.is_pending()).map(|(task, _)| *task)
        };
        let Some(task) = task else { return Ok(()); };
        let Some(target) = targets.iter().find(|target| target.task_id == task) else { return Ok(()); };

        let started = (|| {
            let (Some(leash), Some(destination)) = (target.leash.clone(), target.screen_bounds) else {
                return Ok(false);
            };
            if !leash.is_valid()? { return Ok(false); }
            let offset = target_offset(target, destination);
            let card_geometry = if let Some(card) = self.card_for_task_id(view, task)? {
                let index = view.index_of_child(card.view())?;
                if (index - self.paged.next_page()).abs() <= 1 {
                    Some(TaskView::with_result(&card, |task| task.fullscreen_launch_geometry(card.view()))?)
                } else { None }
            } else { None };
            let (frame, animation) = match card_geometry {
                Some((bounds, radius)) if bounds[0] < bounds[2] && bounds[1] < bounds[3] => {
                    let frame = TaskWindowFrame::new(leash, bounds, destination, offset, radius, false)?;
                    let animation = unsafe { frame.pending_animation() }?;
                    (frame, animation)
                }
                _ => {
                    let profile = self.activity()?.device_profile()?;
                    let frame = TaskWindowFrame::centered(leash, destination, offset,
                        [offset[0] + profile.width_px / 2, offset[1] + profile.height_px / 2])?;
                    let interpolation = native_interpolator_client::Interpolator::accelerate_decelerate();
                    let animation = unsafe { frame.animate(&interpolation) }?;
                    (frame, animation)
                }
            };
            unsafe { self.start_live_task_animation(&controller, frame, animation, None) }?;
            Ok(true)
        })();
        match started {
            Ok(true) => Ok(()),
            Ok(false) => unsafe { self.finish_recents_animation(view, false, None) },
            Err(failure) => Err::<(), _>(failure).and(unsafe { self.finish_recents_animation(view, false, None) }),
        }
    }

    unsafe fn start_live_task_animation(&self, controller: &Arc<Controller>, frame: Rc<TaskWindowFrame>,
        mut animation: PendingAnimation, completed: Option<LaunchCompleted>) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let original = self.original_view()?;
        let completion_view = original.clone();
        let completion_frame = frame.clone();
        let completion_controller = Arc::downgrade(controller);
        let callback = RefCell::new(completed);
        let events = AnimationEvents::new(|| Ok(()), move |success| {
            let released = completion_frame.close();
            let finished = unsafe { Self::complete_live_task(&completion_view, &completion_controller, success) };
            let callback = callback.borrow_mut().take();
            released.and(finished).and(callback.map_or(Ok(()), |callback| callback()))
        });
        animation.add_listener(&events)?;
        let (animation, _) = animation.build()?;
        let animation = Rc::new(animation);
        let root = activity.activity_source()?.rooted()?;
        frame.apply(0.0)?;
        self.live_task_launch.replace(Some(animation.clone()));
        if let Err(error) = animation.start_rooted(&root, activity.application_context().source_binding()) {
            self.live_task_launch.take();
            let _ = frame.close();
            let _ = unsafe { original.with_rooted(|view| self.finish_recents_animation(view.view(), false, None)) };
            return Err(error);
        }
        Ok(())
    }

    unsafe fn complete_live_task(
        original: &ViewWeak,
        controller: &std::sync::Weak<Controller>,
        success: bool,
    ) -> Result<(), CallbackFailure> {
        let Some(controller) = controller.upgrade() else { return Ok(()); };
        if !original.is_alive() { return Ok(()); }
        let view = original.rooted()?;
        unsafe { RecentsView::with_view(&view, |overview, view| {
            let active = overview.recents_animation_controller.borrow().as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &controller));
            if !active || overview.live_task_launch.take().is_none() { return Ok(()); }
            let after_finish = if success {
                let original = original.clone();
                Some(Runnable::new(move || {
                    if !original.is_alive() { return Ok(()); }
                    let view = original.rooted()?;
                    RecentsView::with_view(&view, |overview, _| {
                        let activity = overview.activity()?;
                        let states = activity.state_manager()?;
                        states.move_to_rest_state()?;
                        states.reapply_state(false)
                    })
                }))
            } else {
                None
            };
            overview.finish_recents_animation(view, false, after_finish.as_ref())
        }) }
    }

    pub(super) fn cancel_live_task_launch(&self) -> Result<(), CallbackFailure> {
        let animation = self.live_task_launch.take();
        animation.map_or(Ok(()), |animation| animation.cancel())
    }
}

fn target_offset(target: &RemoteAnimationTarget, destination: [i32; 4]) -> [i32; 2] {
    let local = target.local_bounds.map(|bounds| [bounds[0], bounds[1]]).or(target.position);
    local.map_or([0, 0], |[x, y]| [destination[0] - x, destination[1] - y])
}
