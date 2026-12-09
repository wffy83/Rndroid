// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherRecentsView state listener and the cards' shared visibility lifecycle.
use super::*;
use crate::{
    launcher_state::LauncherState,
    util::looper_executor::Runnable,
};

impl RecentsView {
    pub(super) unsafe fn start_overview_state(&self, view: &View, state: LauncherState)
        -> Result<(), CallbackFailure> {
        let in_overview = state == LauncherState::Overview;
        unsafe { self.set_overview_state_enabled(view, in_overview) }?;
        let grid = in_overview && self.activity()?.device_profile()?.is_tablet;
        if self.grid_enabled.replace(grid) != grid {
            view.request_layout()?;
        }
        self.set_frozen_visibility(view, true)
    }

    pub(super) unsafe fn finish_overview_state(&self, view: &View, state: LauncherState)
        -> Result<(), CallbackFailure> {
        if matches!(state, LauncherState::Normal | LauncherState::AllApps
            | LauncherState::SpringLoaded | LauncherState::EditMode) {
            unsafe { self.reset_overview(view) }?;
        }
        let show_overlay = matches!(state, LauncherState::Overview | LauncherState::OverviewModalTask);
        self.overlay_enabled.set(show_overlay);
        self.update_card_overlays(view)?;
        self.set_frozen_visibility(view, false)?;
        if state != LauncherState::OverviewModalTask && self.select_enabled.replace(false) {
            self.set_task_modalness(view, 0.0)?;
        }
        Ok(())
    }

    pub(crate) unsafe fn reset_overview(&self, view: &View) -> Result<(), CallbackFailure> {
        unsafe { self.unload_thumbnails(view) }?;
        self.running_task_id.set(-1);
        self.ignore_reset_task_id.set(-1);
        self.focused_task_id.set(-1);
        self.task_list_change_id.set(-1);
        self.task_load_request.borrow_mut().take();
        if self.recents_animation_controller.borrow().is_some() {
            unsafe { self.finish_recents_animation(view, true, None) }?;
        }
        let activity = self.activity()?;
        let executor = activity.class_statics().executors(activity.application_context())?.main.clone();
        let original = self.original_view()?;
        let source = activity.activity_source()?.rooted_shared()?;
        executor.post(Runnable::new(move || unsafe {
            RecentsView::with_view(&original.rooted()?, |overview, view| {
                overview.paged.set_current_page(view, overview, 0, -1)?;
                overview.paged.reset_touch_state()?;
                overview.actions(view).with_fields(|_, actions| actions.set_enabled(true))?;
                if overview.orientation()?.set_gesture_active(false)? {
                    overview.update_orientation_handler(view, false)?;
                }
                Ok(())
            })
        }), &source)
    }

    fn set_frozen_visibility(&self, view: &View, frozen: bool) -> Result<(), CallbackFailure> {
        if self.freeze_visibility.replace(frozen) != frozen && !frozen {
            self.set_visibility(view, if self.content_alpha.get() > 0.0 { 0 } else { 4 })?;
        }
        Ok(())
    }

    pub(super) fn update_card_overlays(&self, view: &View) -> Result<(), CallbackFailure> {
        let is_grid = self.grid_enabled.get() && self.activity()?.device_profile()?.is_tablet;
        let axis = usize::from(self.orientation_handler.get()
            != crate::quickstep::util::recents_oriented_state::Handler::Portrait);
        let start = view.scroll()?[axis] as f32;
        let end = start + view.measured_size()?[axis] as f32;
        let current = self.paged.next_page();
        self.for_each_task_view(view, |task, child| {
            let full = if is_grid {
                let bounds = child.bounds()?;
                let (translation, scale) = task.persistent_position();
                let child_start = bounds[axis] as f32 + translation[axis];
                let size = (bounds[axis + 2] - bounds[axis]) as f32 * scale;
                child_start >= start && child_start + size <= end
            } else {
                view.index_of_child(child)? == current
            };
            task.set_accessible_overlay(child, self.overlay_enabled.get() && full)
        })
    }

    pub(crate) unsafe fn update_state_empty_message(&self, view: &View) -> Result<(), CallbackFailure> {
        unsafe { self.empty.update_message(view, self.task_view_count(view)?) }
    }

    pub(crate) fn content_alpha(&self) -> f32 { self.content_alpha.get() }
    pub(crate) fn adjacent_offset(&self) -> f32 { self.adjacent_horizontal_offset.get() }
    pub(crate) fn secondary_translation(&self) -> f32 { self.task_secondary_translation.get() }
    pub(crate) fn modalness(&self) -> f32 { self.task_modalness.get() }
    pub(crate) fn grid_progress(&self) -> f32 { self.grid_progress.get() }
    pub(crate) fn splash_alpha(&self) -> f32 { self.thumbnail_splash_alpha.get() }
    pub(crate) fn fullscreen_progress(&self) -> f32 { self.fullscreen_progress.get() }

    pub(crate) fn clear_all_visibility_alpha(&self, view: &View) -> Result<f32, CallbackFailure> {
        self.with_clear_all(view, |clear| {
            Ok(clear.fields().visibility_alpha())
        })
    }

    pub(crate) fn actions_visibility_alpha(&self, view: &View) -> Result<f32, CallbackFailure> {
        self.actions(view).with_fields(|actions, _| actions.visibility_alpha())
    }

    pub(crate) unsafe fn overview_animation_frame(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.handle_task_stack_changes.get() {
            unsafe { self.reload_if_needed(view) }?;
        }
        self.update_card_overlays(view)
    }

    pub(crate) fn next_overview_page(&self) -> i32 {
        self.paged.next_page()
    }

    pub(crate) unsafe fn start_home(&self) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let manager = activity.state_manager()?;
        let animated = manager.should_animate_state_change()?;
        unsafe { manager.go_to_state(crate::launcher_state::LauncherState::Normal) }?;
        activity.close_open_floating_views(animated, crate::abstract_floating_view::TYPE_ALL)
    }

    pub(super) unsafe fn handle_overview_touch(&self, view: &View,
        event: native_motion_event_client::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        const DOWN: i32 = 0;
        const UP: i32 = 1;
        const MOVE: i32 = 2;
        const CANCEL: i32 = 3;
        const EDGE_NAV_BAR: i32 = 256;

        self.paged.touch(view, self, event)?;
        let handling = self.paged.is_handling_touch();
        let action = event.action()?;
        match action {
            DOWN => {
                let position = [event.x(0)? as i32, event.y(0)? as i32];
                if !handling && self.task_modalness.get() <= 0.0 {
                    if self.empty.showing() {
                        self.touch_down_to_start_home.set(true);
                    } else {
                        let in_dead_zone = self.in_home_dead_zone(view, position)?;
                        if !in_dead_zone && event.edge_flags()? & EDGE_NAV_BAR == 0 {
                            self.touch_down_to_start_home.set(true);
                        }
                    }
                }
                self.down_position.set(position);
            }
            MOVE if self.touch_down_to_start_home.get() => {
                let [down_x, down_y] = self.down_position.get();
                let dx = down_x.wrapping_sub(event.x(0)? as i32) as f32;
                let dy = down_y.wrapping_sub(event.y(0)? as i32) as f32;
                if handling || dx * dx + dy * dy > self.squared_touch_slop.get() {
                    self.touch_down_to_start_home.set(false);
                }
            }
            UP => {
                if self.touch_down_to_start_home.get() { unsafe { self.start_home() }?; }
                self.touch_down_to_start_home.set(false);
            }
            CANCEL => self.touch_down_to_start_home.set(false),
            _ => {}
        }
        Ok(self.paged.is_handling_touch())
    }

    fn in_home_dead_zone(&self, view: &View, [x, y]: [i32; 2]) -> Result<bool, CallbackFailure> {
        let clear_zone = self.clear_all_dead_zone.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task_zone = self.task_dead_zone.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let clear_visible = self.with_clear_all(view, |clear| {
            let clear = clear.view();
            clear_zone.set([0; 4])?;
            let [left, _, right, _] = clear.bounds()?;
            if right.wrapping_sub(left) > 0 {
                let vertical = view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dimension(crate::r::DIMEN_RECENTS_CLEAR_ALL_DEADZONE_VERTICAL_MARGIN)
                    .map_err(|error| error.into_callback_failure())?;
                let horizontal = view.padding()?[2] / 2;
                let [left, top, right, bottom] = clear.hit_rect()?;
                clear_zone.set([left.wrapping_sub(horizontal), top.wrapping_sub(vertical),
                    right.wrapping_add(horizontal), bottom.wrapping_add(vertical)])?;
            }
            Ok(clear.alpha()? == 1.0)
        })?;
        task_zone.set([0; 4])?;
        let count = self.task_view_count(view)?;
        if count > 0 {
            let first = self.task_at(view, 0)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let last = self.task_at(view, count - 1)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let [left, top, right, bottom] = last.view().hit_rect()?;
            let first = first.view().bounds()?;
            let union = if first[0] >= first[2] || first[1] >= first[3] { [left, top, right, bottom] }
                else if left >= right || top >= bottom { first }
                else { [left.min(first[0]), top.min(first[1]), right.max(first[2]), bottom.max(first[3])] };
            task_zone.set(union)?;
        }
        Ok((clear_visible && clear_zone.contains(x, y)?)
            || task_zone.contains(x.wrapping_add(view.scroll()?[0]), y)?)
    }

    pub(crate) fn snap_to_default_overview_page(&self, view: &View, duration: i32)
        -> Result<(), CallbackFailure> {
        self.paged.snap_to_page(view, self, 0, duration).map(|_| ())
    }
}
