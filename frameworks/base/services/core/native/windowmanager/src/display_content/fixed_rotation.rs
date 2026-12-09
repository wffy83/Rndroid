// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The simulated display configuration for an Activity launching in another orientation.
use super::*;
use crate::window_manager::display_area::ordering_failure;
use crate::window_manager::window_token::WindowTokenReference;
use native_framework::native_handler_runtime::{HandlerError, MessageOptions, TypedEventDispatcher};

impl DisplayContent {
    fn simulated_display_for_rotation(&self, rotation: i32)
        -> Result<(DisplayInfo, Configuration, DisplayFrames), CallbackFailure> {
        let flipped = rotation == 1 || rotation == 3;
        let (base_width, base_height) = {
            let base = self.base_display_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (base.base_width, base.base_height)
        };
        let (width, height) = if flipped { (base_height, base_width) } else { (base_width, base_height) };
        let mut info = self.display_info_for_policy().map_err(ordering_failure)?;
        info.rotation = rotation;
        info.logical_width = width;
        info.logical_height = height;
        let bounds = Rect { left: 0, top: 0, right: width, bottom: height };
        let mut config = Configuration::default();
        config.window.bounds = bounds;
        config.window.max_bounds = bounds;
        self.compute_screen_app_configuration_for_initial_ready(&mut config, &info)
            .map_err(PlacementError::into_callback_failure)?;
        let app = config.window.app_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        info.app_width = app.width();
        info.app_height = app.height();
        let cutout = self.calculate_display_cutout_for_rotation(rotation).map_err(CallbackFailure::from_boxed)?;
        info.cutout = (!cutout.is_empty()).then_some(Cutout(cutout));
        let policy = self.display_policy_for_insets().map_err(ordering_failure)?;
        info.smallest_nominal_app_width = 1 << 30;
        info.smallest_nominal_app_height = 1 << 30;
        info.largest_nominal_app_width = 0;
        info.largest_nominal_app_height = 0;
        for direction in 0..4 {
            let (width, height) = if direction % 2 == 0 { (base_width, base_height) }
                else { (base_height, base_width) };
            let frame = policy.decor_insets_info(direction, width, height)
                .map_err(PlacementError::into_callback_failure)?.config_frame();
            info.smallest_nominal_app_width = info.smallest_nominal_app_width.min(frame.width());
            info.smallest_nominal_app_height = info.smallest_nominal_app_height.min(frame.height());
            info.largest_nominal_app_width = info.largest_nominal_app_width.max(frame.width());
            info.largest_nominal_app_height = info.largest_nominal_app_height.max(frame.height());
        }
        let density = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_metrics.density;
        config.smallest_screen_width_dp = (info.smallest_nominal_app_width as f32 / density + 0.5) as i32;
        let frames = self.temporary_decor_display_frames(rotation, width, height)
            .map_err(PlacementError::into_callback_failure)?;
        Ok((info, config, frames))
    }

    fn fixed_rotation_launching_app(&self) -> Option<Arc<ActivityRecord>> {
        self.fixed_rotation_launching_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(super) fn set_fixed_rotation_launching_app(&self, activity: &Arc<ActivityRecord>, rotation: i32)
        -> Result<(), CallbackFailure> {
        let previous = self.fixed_rotation_launching_app();
        let controller = self.transition_controller_for_activity_start()?;
        let target = WindowTokenReference::Activity(activity.clone());
        if let Some(previous) = previous.as_ref() {
            let previous_rotation = previous.window_configuration_for_ordering()?.rotation;
            if Arc::ptr_eq(previous, activity) && previous_rotation == rotation { return Ok(()); }
            if previous_rotation == rotation && controller.is_container_in_transition(previous.as_ref())? {
                target.link_fixed_rotation(&WindowTokenReference::Activity(previous.clone()))?;
                if !self.fixed_rotation_listener()?.animating_recents.as_ref().is_some_and(|recents|
                    Arc::ptr_eq(recents, activity)) {
                    self.publish_fixed_rotation_launch(Some(activity.clone()), rotation)?;
                }
                return Ok(());
            }
        }
        if !activity.has_fixed_rotation_transform()? {
            let (info, configuration, frames) = self.simulated_display_for_rotation(rotation)?;
            target.apply_fixed_rotation(self, info, frames, configuration)?;
        }
        if let Err(error) = self.publish_fixed_rotation_launch(Some(activity.clone()), rotation) {
            if let Err(restored) = target.finish_fixed_rotation(None) {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "DisplayContent", &format!("Could not restore configuration after fixed rotation publication: {restored}"));
            }
            return Err(error);
        }
        if let Some(previous) = previous.filter(|previous| !Arc::ptr_eq(previous, activity)) {
            WindowTokenReference::Activity(previous).finish_fixed_rotation(None)?;
        }
        Ok(())
    }

    fn publish_fixed_rotation_launch(&self, activity: Option<Arc<ActivityRecord>>, rotation: i32)
        -> Result<(), CallbackFailure> {
        let previous = self.fixed_rotation_launching_app();
        let service = self.window_manager_for_orientation()?;
        let controller = self.transition_controller_for_activity_start()?;
        if let (None, Some(activity)) = (&previous, &activity) {
            service.dispatch_fixed_rotation(self.display_id_for_root(), Some(rotation))?;
            let delay = self.fixed_rotation_listener()?.animating_recents.as_ref().is_some_and(|recents|
                Arc::ptr_eq(recents, activity)) || controller.is_transient_launch(activity.as_ref())?;
            let current = self.rotation_for_relayout()?;
            if delay {
                let event = DebounceFixedRotation { display: self.self_reference.clone() };
                let result = service.handler_for_display_rotation().typed(Arc::new(FixedRotationDispatcher))
                    .send_delayed(event, 250, MessageOptions::default());
                match result {
                    Ok(()) | Err(HandlerError::QueueClosed) => {},
                    Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            } else {
                self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .start_async_rotation(current, rotation)?;
            }
        } else if previous.is_some() && activity.is_none() {
            let retired = self.fixed_rotation_launching_app.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
            let notified = service.dispatch_fixed_rotation(self.display_id_for_root(), None);
            let finished = controller.is_collecting_container(self).and_then(|collecting| {
                if collecting { Ok(()) } else { self.finish_async_rotation_if_possible() }
            });
            return notified.and(finished);
        }
        let retired = std::mem::replace(&mut *self.fixed_rotation_launching_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), activity);
        drop(retired);
        Ok(())
    }

    pub(super) fn clear_fixed_rotation_launching_app(&self) -> Result<(), CallbackFailure> {
        let Some(activity) = self.fixed_rotation_launching_app() else { return Ok(()); };
        let result = WindowTokenReference::Activity(activity).finish_fixed_rotation(None);
        result.and(self.publish_fixed_rotation_launch(None, -1))
    }

    pub(super) fn apply_rotation_and_finish_fixed_rotation(&self, old: i32, new: i32)
        -> Result<(), CallbackFailure> {
        if let Some(activity) = self.fixed_rotation_launching_app() {
            let apply = || self.apply_shell_rotation(old, new);
            let result = WindowTokenReference::Activity(activity).finish_fixed_rotation(Some(&apply));
            result.and(self.publish_fixed_rotation_launch(None, -1))
        } else {
            self.apply_shell_rotation(old, new)
        }
    }

    pub(super) fn continue_orientation_after_app_transition(&self) -> Result<(), CallbackFailure> {
        if self.fixed_rotation_launching_app().is_none()
            || self.pinned_controller_for_activity()?.should_defer_orientation_change() {
            return Ok(());
        }
        let orientation = self.orientation_for_launch()?;
        if self.display_rotation_for_configuration().map_err(ordering_failure)?
            .update_orientation_for_launch(orientation, false)? {
            return self.send_new_configuration_for_rotation();
        }
        if self.remote_display_change_for_rotation()?.is_waiting_for_remote_display_change() {
            return Ok(());
        }
        self.clear_fixed_rotation_launching_app()
    }

    pub(in crate::window_manager) fn finish_fixed_rotation_transition_for_activity(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let listener = self.fixed_rotation_listener()?;
        if let Some(recents) = listener.animating_recents.as_ref() {
            if Arc::ptr_eq(recents, activity) || listener.recents_will_be_top { return Ok(()); }
        }
        let target = WindowTokenReference::Activity(activity.clone());
        let Some(launching) = self.fixed_rotation_launching_app() else {
            return target.finish_fixed_rotation(None);
        };
        let controller = self.transition_controller_for_activity_start()?;
        let rotated = WindowTokenReference::Activity(launching.clone());
        if rotated.has_same_fixed_rotation(&target)? {
            for token in rotated.fixed_rotation_associates()?.iter().rev() {
                if let Some(activity) = token.as_activity_record() {
                    if controller.is_container_in_transition(activity.as_ref())? { return Ok(()); }
                }
            }
        } else {
            let Some(task) = activity.task_for_info().map_err(ordering_failure)? else { return Ok(()); };
            let Some(launch_task) = launching.task_for_info().map_err(ordering_failure)? else { return Ok(()); };
            if !Arc::ptr_eq(&task, &launch_task) || controller.is_container_in_transition(task.as_ref())? {
                return Ok(());
            }
        }
        self.continue_orientation_after_app_transition()
    }

    pub(in crate::window_manager) fn request_activity_fixed_rotation_cancel(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let controller = self.transition_controller_for_activity_start()?;
        if !controller.is_shell_transitions_enabled() { return Ok(()); }
        let display = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.request_fixed_rotation_cancel(activity.clone(), display)?;
        controller.set_activity_start_ready(activity.as_ref(), true)
    }
}

struct DebounceFixedRotation { display: Weak<DisplayContent> }
struct FixedRotationDispatcher;
impl TypedEventDispatcher<DebounceFixedRotation> for FixedRotationDispatcher {
    fn dispatch(&self, event: DebounceFixedRotation) {
        self.try_dispatch(event).expect("fixed rotation debounce callback");
    }

    fn try_dispatch(&self, event: DebounceFixedRotation) -> Result<(), CallbackFailure> {
        let Some(display) = event.display.upgrade() else { return Ok(()); };
        let service = display.window_manager_for_orientation()?;
        service.global_lock_for_animator()?.with_lock(|| {
            let Some(activity) = display.fixed_rotation_launching_app() else { return Ok(()); };
            if display.async_rotation_controller_for_drawing()?.is_some() { return Ok(()); }
            let current = display.rotation_for_relayout()?;
            let target = activity.window_configuration_for_ordering()?.rotation;
            display.start_async_rotation(current, target)?;
            if display.async_rotation_controller_for_drawing()?.is_some() {
                let pending = display.pending_transaction_for_container()?;
                PendingTransactionLease::new(pending).map_err(ordering_failure)?.transaction().apply();
            }
            Ok(())
        })
    }
}
