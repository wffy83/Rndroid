// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/RunningTasks.java
// Copyright (C) 2017 The Android Open Source Project

//! RunningTasks policy under the existing ATMS/WMS global monitor.
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskPermission, ActivityTaskStarterTask,
    CallerIdentity, TaskDescriptionInfo};
use native_framework::{
    native_activity_task_manager_framework::running_tasks::RunningTasksQuery,
    native_binder_death::failure::status_to_callback_failure,
    native_binder_process::{calling_pid, calling_uid},
    native_handler_runtime::CallbackFailure,
    native_system_clock_client::elapsed_realtime,
    native_user_handle::get_user_id,
};
use std::sync::Arc;

const INVALID_DISPLAY: i32 = -1;
const ACTIVITY_TYPE_HOME: i32 = 2;
const ACTIVITY_TYPE_RECENTS: i32 = 3;

impl ActivityTaskManagerAuthority {
    /// Query the original visible and running Task hierarchy with Binder caller validation.
    pub fn get_tasks(&self, query: RunningTasksQuery)
        -> Result<Vec<Arc<TaskDescriptionInfo>>, CallbackFailure> {
        let caller = CallerIdentity { uid: calling_uid(), pid: calling_pid() };
        let check = |permission| {
            self.permissions.has_permission(caller, permission)
                .map_err(|error| CallbackFailure::new(std::io::Error::other(error)))
        };
        let cross_user = check(ActivityTaskPermission::InteractAcrossUsers)?
            || check(ActivityTaskPermission::InteractAcrossUsersFull)?;
        let caller_user = get_user_id(caller.uid as i32);
        let users = self.context().user_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let profiles = users.profile_ids(caller_user, true).map_err(status_to_callback_failure)?;

        let _monitor = self.global_lock.monitor.enter();
        let allowed = self.is_get_tasks_allowed(caller)?;
        if query.maximum <= 0 {
            return Ok(Vec::new());
        }
        let root = self.root_for_task_organizer()?;
        let mut visible = Vec::new();
        let mut invisible = Vec::new();
        let mut focused = Vec::new();
        root.for_each_display_running_tasks(
            (query.display_id != INVALID_DISPLAY).then_some(query.display_id),
            &mut |task| focused.extend(task),
            &mut |task| {
                if !task.has_non_finishing_activity_for_running_tasks()? {
                    return Ok(());
                }
                let (uid, user) = task.owner_for_running_tasks()?;
                if uid != caller.uid as i32 {
                    if user != caller_user && !cross_user && !profiles.contains(&user) {
                        return Ok(());
                    }
                    if !allowed {
                        return Ok(());
                    }
                }
                if query.filter_only_visible_recents {
                    let props = task.recent_task_properties()?;
                    if !matches!(props.activity_type, ACTIVITY_TYPE_HOME | ACTIVITY_TYPE_RECENTS)
                        && !self.recent_tasks.is_visible_recent_task(self, &task, &props)?
                    {
                        return Ok(());
                    }
                }
                if task.visible_for_running_tasks()? {
                    visible.push(task);
                } else {
                    invisible.push(task);
                }
                Ok(())
            },
        )?;
        let visible_count = visible.len();
        let mut ordered = Vec::new();
        // Move visible focused tasks to the front in display traversal order,
        // using the actual Task allocation instead of a lookup by task ID.
        for front in focused {
            if let Some(index) = visible.iter().position(|task| Arc::ptr_eq(task, &front)) {
                ordered.push(visible.remove(index));
            }
        }
        ordered.extend(visible);
        ordered.extend(invisible);
        let count = ordered.len().min(query.maximum as usize);
        let now = elapsed_realtime();
        ordered.into_iter().take(count).enumerate().map(|(index, task)| {
            let active_time = (index < visible_count).then(|| now.wrapping_add((count - index) as i64));
            task.running_task_info(query.keep_intent_extra, allowed, active_time)
        }).collect()
    }
}

/// RootWindowContainer supplies one focus event per selected DisplayContent.
pub type RunningTasksFocus<'a> = dyn FnMut(Option<Arc<dyn ActivityTaskStarterTask>>) + 'a;
/// RootWindowContainer visits each leaf Task from front to back under the same monitor.
pub type RunningTasksVisitor<'a> =
    dyn FnMut(Arc<dyn ActivityTaskStarterTask>) -> Result<(), CallbackFailure> + 'a;
