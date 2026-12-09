// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Apply RecentTasksList's successful plan to the actual RecentsView children.
use super::*;
use crate::quickstep::{
    recent_tasks_list::{TaskFilter, Tasks},
    views::task_view::TaskCardContent,
};
use std::sync::atomic::{AtomicI32, Ordering};

const INVALID_TASK: i32 = -1;
const UNASSIGNED_REQUEST: i32 = i32::MIN;
type CardIdentity = [Option<(i32, i32)>; 2];

impl RecentsView {
    pub(crate) fn has_running_task_view(&self) -> bool {
        self.running_task_id.get() != INVALID_TASK
    }

    pub(crate) unsafe fn return_to_running_task(&self, view: &View) -> Result<bool, CallbackFailure> {
        let id = self.running_task_id.get();
        if id == INVALID_TASK { return Ok(false); }
        for index in 0..self.task_view_count(view)? {
            let card = self.task_at(view, index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !TaskView::with_result(&card, |task| Ok(task.view_id() == id))? { continue; }
            if self.grid_enabled.get() {
                return Err(crate::boundary("Overview Back requires the grid task visibility calculation"));
            }
            if index == self.paged.next_page() {
                unsafe { self.launch_task_card(&card, None) }?;
            } else {
                self.paged.snap_to_page_with_default_duration(view, self, index)?;
            }
            return Ok(true);
        }
        Ok(false)
    }
    pub(super) fn current_model(&self) -> Result<Arc<crate::quickstep::recents_model::RecentsModel>, CallbackFailure> {
        self.model.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub unsafe fn set_overview_state_enabled(&self, view: &View, enabled: bool)
        -> Result<(), CallbackFailure> {
        let changed = self.overview_enabled.replace(enabled) != enabled;
        if !enabled {
            self.touch_down_to_start_home.set(false);
            self.cancel_rotation_fade(view)?;
            unsafe { self.cancel_dismissal(view) }?;
        }
        if changed {
            unsafe { self.update_task_stack_listener_state(view) }?;
            self.orientation()?.set_rotation_watcher_enabled(enabled)?;
        }
        Ok(())
    }

    pub(crate) unsafe fn reload_if_needed(&self, _view: &View) -> Result<(), CallbackFailure> {
        let model = self.current_model()?;
        if model.is_task_list_valid(self.task_list_change_id.get())? {
            return Ok(());
        }
        let original = self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pending_request = Arc::new(AtomicI32::new(UNASSIGNED_REQUEST));
        let completion_request = Arc::downgrade(&pending_request);
        let callback = Arc::new(move |groups: Tasks| {
            let Some(completion) = completion_request.upgrade() else { return Ok(()); };
            let request = completion.load(Ordering::Acquire);
            if request == UNASSIGNED_REQUEST { return Ok(()); }
            let view = original.rooted()?;
            unsafe { RecentsView::with_view(&view, |owner, view| {
                let mut slot = owner.task_load_request.borrow_mut();
                if !slot.as_ref().is_some_and(|current| Arc::ptr_eq(current, &completion)) {
                    return Ok(());
                }
                slot.take();
                drop(slot);
                if !owner.current_model()?.is_task_list_valid(request)? {
                    return owner.reload_if_needed(view);
                }
                owner.apply_load_plan(view, groups)
            }) }
        });
        let request = model.get_tasks(Some(callback), self.task_filter())?;
        self.task_list_change_id.set(request);
        pending_request.store(request, Ordering::Release);
        self.task_load_request.replace(Some(pending_request));
        Ok(())
    }

    pub(super) fn task_filter(&self) -> TaskFilter {
        let package = self.filter.borrow().as_ref().and_then(RecentsFilterState::package_filter);
        Arc::new(move |group| {
            let Some(package) = &package else { return true; };
            group.tasks.as_ref().into_iter().flatten().flatten().any(|task| {
                task.task_info().base_intent_package().as_ref() == Some(package.as_ref())
            })
        })
    }

    pub(super) fn card_for_task_id(&self, view: &View, task_id: i32)
        -> Result<Option<ViewResult>, CallbackFailure> {
        for index in 0..self.task_view_count(view)? {
            let child = self.task_at(view, index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let matches = TaskView::with_result(&child, |task| Ok(task.task_identity()
                .into_iter().flatten().any(|(id, _)| id == task_id)))?;
            if matches { return Ok(Some(child)); }
        }
        Ok(None)
    }

    pub(crate) fn task_at(&self, view: &View, index: i32) -> Result<Option<ViewResult>, CallbackFailure> {
        if index < 0 || index >= self.task_view_count(view)? {
            return Ok(None);
        }
        view.child_at(index)
    }

    fn ids_at(&self, view: &View, page: i32) -> Result<CardIdentity, CallbackFailure> {
        self.task_at(view, page)?
            .map(|child| TaskView::with_result(&child, |task| Ok(task.task_identity())))
            .transpose().map(|ids| ids.unwrap_or([None; 2]))
    }

    fn ids_for_view(&self, view: &View, id: i32) -> Result<CardIdentity, CallbackFailure> {
        if id != INVALID_TASK {
            for index in 0..self.task_view_count(view)? {
                let child = view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(ids) = TaskView::with_result(&child, |task| {
                    Ok((task.view_id() == id).then(|| task.task_identity()))
                })? {
                    return Ok(ids);
                }
            }
        }
        Ok([None; 2])
    }

    pub(super) fn for_each_task_view(&self, view: &View,
        mut call: impl FnMut(&TaskView, &View) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        for index in 0..self.task_view_count(view)? {
            let child = view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            TaskView::with_result(&child, |task| call(task, child.view()))?;
        }
        Ok(())
    }

    fn pool_for_task(&self, grouped: bool) -> Result<Arc<ViewPool<TaskView>>, CallbackFailure> {
        let pool = if grouped { &self.grouped_pool } else { &self.task_pool };
        pool.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) unsafe fn remove_tasks_and_clear_all(&self, view: &View) -> Result<(), CallbackFailure> {
        self.with_clear_all(view, |button| view.remove_view(Some(button.view())))?;
        let count = view.child_count()?;
        for index in (0..count).rev() {
            let child = view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { self.remove_task_card(view, &child) }?;
        }
        Ok(())
    }

    pub(super) unsafe fn remove_task_card(&self, view: &View, card: &ViewResult) -> Result<(), CallbackFailure> {
        let grouped = TaskView::with_result(card, |task| Ok(task.is_grouped()))?;
        view.remove_view(Some(card.view()))?;
        unsafe { TaskView::with_result(card, |task| task.recycle(card.view())) }?;
        self.pool_for_task(grouped)?.recycle_view(card)
    }

    pub(super) unsafe fn apply_load_plan(&self, view: &View, groups: Tasks) -> Result<(), CallbackFailure> {
        if self.pending_dismissal.borrow().is_some() {
            self.deferred_dismiss_load.replace(Some(groups));
            return Ok(());
        }
        // Plan conversion precedes detaching the active cards. An invalid snapshot
        // keeps the current children, focus, and scroll state intact.
        let load = groups.iter().rev().map(|group|
            TaskCardContent::from_group(group, |user| group.task_user_locked(user)))
            .collect::<Result<Vec<_>, _>>()?;
        let old_page = self.paged.current_page();
        let current = self.ids_at(view, old_page)?;
        let focused = self.ids_for_view(view, self.focused_task_id.get())?;
        let running = self.ids_for_view(view, self.running_task_id.get())?;
        let animated = self.running_animation_task.get();
        let settling = self.paged.pending_page().is_some();
        unsafe { self.remove_tasks_and_clear_all(view) }?;
        self.load_plan_ever_applied.set(true);
        if load.is_empty() {
            self.running_task_id.set(INVALID_TASK);
            self.focused_task_id.set(INVALID_TASK);
            self.ignore_reset_task_id.set(INVALID_TASK);
            self.paged.set_current_page_field(0);
            self.paged.abort_scroller_animation(view, self, true)?;
            self.paged.reset_touch_state()?;
            if self.paged.is_page_scrolls_initialized(view)? {
                self.paged.on_page_scrolls_initialized()?;
            }
            return unsafe { self.update_load_plan_state(view) };
        }

        let mut matched_current = None;
        let mut matched_focused = None;
        let mut matched_running = None;
        let mut first_id = INVALID_TASK;
        for (page, content) in load.into_iter().enumerate() {
            let ids = content.identity();
            let child = self.pool_for_task(content.is_grouped())?.get_view(&view.owner())?;
            let id = self.next_task_view_id.get();
            self.next_task_view_id.set(if id == i32::MAX { 0 } else { id + 1 });
            if page == 0 { first_id = id; }
            if ids == current { matched_current = Some(page as i32); }
            if ids == focused { matched_focused = Some(id); }
            if animated.map_or(ids == running, |key| ids.contains(&Some(key))) {
                matched_running = Some((page as i32, id));
            }
            view.add_view_default(Some(child.view()))?;
            let task = child.fields();
            unsafe { task.bind(child.view(), content, id) }?;
            task.set_stable_alpha(child.view(), self.content_alpha.get())?;
        }
        self.with_clear_all(view, |button| view.add_view_default(Some(button.view())))?;
        let activity = self.activity()?;
        let grid_only = crate::config::feature_flags::FeatureFlags::enable_grid_only_overview(
            activity.application_context())?;
        self.focused_task_id.set(if grid_only { INVALID_TASK } else { matched_focused.unwrap_or(first_id) });
        self.running_task_id.set(matched_running.map_or(INVALID_TASK, |(_, id)| id));
        unsafe { self.update_child_task_orientations(view) }?;
        let page = if settling {
            self.paged.set_current_page_field(old_page);
            matched_current
        } else {
            matched_running.map(|(page, _)| page).or(Some(0))
        };
        if let Some(page) = page {
            if page != self.paged.current_page() {
                let source = self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.paged.run_on_page_scrolls_initialized(view, Rc::new(move || {
                    let receiver = source.rooted()?;
                    RecentsView::with_view(&receiver, |recents, view|
                        recents.paged.set_current_page(view, recents, page, -1))
                }))?;
            }
        }
        self.ignore_reset_task_id.set(INVALID_TASK);
        unsafe { self.update_size_and_padding(view) }?;
        self.set_recents_grid_progress(view, self.grid_progress.get())?;
        self.set_fullscreen_progress(view, self.fullscreen_progress.get())?;
        unsafe { self.set_task_thumbnail_splash_alpha(view, self.thumbnail_splash_alpha.get()) }?;
        unsafe { self.update_load_plan_state(view) }?;
        self.update_card_overlays(view)?;
        view.request_layout()
    }

    unsafe fn update_load_plan_state(&self, view: &View) -> Result<(), CallbackFailure> {
        let count = self.task_view_count(view)?;
        unsafe { self.empty.update_message(view, count) }?;
        self.actions(view).with_fields(|actions, _| actions.update_hidden_flags(
            super::super::overview_actions_view::HIDDEN_NO_TASKS, count == 0))
    }

    pub(crate) fn selected_task_view(&self, view: &View, next: bool)
        -> Result<Option<ViewResult>, CallbackFailure> {
        if !next { return self.task_at(view, self.paged.next_page()); }
        if let Some(running) = self.running_task_page(view)? {
            if let Some(next) = self.task_at(view, running + 1)? { return Ok(Some(next)); }
            return self.task_at(view, running);
        }
        self.task_at(view, 0)
    }

    pub(super) fn running_task_page(&self, view: &View) -> Result<Option<i32>, CallbackFailure> {
        let running = self.running_task_id.get();
        if running < 0 { return Ok(None); }
        for page in 0..self.task_view_count(view)? {
            if let Some(child) = self.task_at(view, page)? {
                if TaskView::with_result(&child, |task| Ok(task.view_id() == running))? {
                    return Ok(Some(page));
                }
            }
        }
        Ok(None)
    }

    pub(crate) unsafe fn launch_task_card(
        &self,
        card: &native_view_client::ScopedViewResult<'_>,
        completed: Option<crate::quickstep_transition_manager::LaunchCompleted>,
    ) -> Result<bool, CallbackFailure> {
        let controller = self.split_controller.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(controller) = controller {
            if controller.is_split_select_active()? {
                return Err(crate::boundary("The split selection controller owns this task launch"));
            }
        }
        if !crate::image::class_fields()?.task_animation_manager_fields.shell_transitions_enabled()? {
            return Err(crate::boundary("Legacy task-card animation requires AppTransition playback"));
        }
        unsafe { TaskView::with_result(card, |task| {
            if self.running_task_id.get() == task.view_id() && self.remote_target_handles.borrow().is_some() {
                return self.launch_live_task(card.view(), task, completed);
            }
            let launcher = self.activity()?;
            if self.recents_animation_controller.borrow().is_none() {
                return task.launch_recents_task(card.view(), &launcher, completed).map(|launch| launch.is_some());
            }
            let Some(task_id) = task.fullscreen_launch_task_id()? else { return Ok(false); };
            if self.side_task_launch_callback.borrow().as_ref().is_some_and(|(_, launch)| launch.is_pending()) {
                return Ok(false);
            }
            self.side_task_launch_callback.take();
            if let Some(launch) = task.launch_recents_task(card.view(), &launcher, completed)? {
                self.side_task_launch_callback.replace(Some((task_id, launch)));
                return Ok(true);
            }
            Ok(false)
        }) }
    }

    pub(crate) unsafe fn on_recents_tasks_appeared(
        &self,
        view: &View,
        targets: &[native_transition_player_sdk::RemoteAnimationTarget],
    ) -> Result<(), CallbackFailure> {
        unsafe { self.launch_appeared_task(view, targets) }?;
        unsafe { self.reload_if_needed(view) }
    }
}
