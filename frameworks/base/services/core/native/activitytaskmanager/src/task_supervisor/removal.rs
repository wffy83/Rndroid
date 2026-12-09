// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskSupervisor removal on the same WMS Task and AMS process/service authorities.

use super::ActivityTaskSupervisor;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskStarterTask, ActivityTaskPermission};
use native_framework::{native_binder_process::BinderCallingIdentity,
    native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher},
    native_log_output, native_user_handle};
use std::sync::Arc;

const KILL_TASK_PROCESSES_TIMEOUT: i32 = 206;
const KILL_TASK_PROCESSES_TIMEOUT_MS: u64 = 1000;
const TAG: &str = "ActivityTaskManager";

struct DestroyTimeout {
    service: Arc<ActivityTaskManagerAuthority>,
    task: Arc<dyn ActivityTaskStarterTask>,
}

struct DestroyTimeoutDispatcher;
impl TypedEventDispatcher<DestroyTimeout> for DestroyTimeoutDispatcher {
    fn dispatch(&self, event: DestroyTimeout) { self.try_dispatch(event).expect("Task destroy timeout failed"); }

    fn try_dispatch(&self, event: DestroyTimeout) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        if event.task.kill_processes_on_destroyed()? {
            native_log_output::info(native_log_output::SYSTEM, TAG,
                &format!("Destroy timeout of remove-task, attempt to kill task {}", event.task.launch_task_id()));
            event.service.supervisor.kill_task_processes_if_possible(&event.service, &event.task)?;
        }
        Ok(())
    }
}

impl ActivityTaskManagerAuthority {
    #[cfg(native_services_image)]
    pub(in crate::native_activity_task_manager) fn remove_dream_root_tasks(&self) -> Result<(), CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::RemoveTasks,
            "android.permission.REMOVE_TASKS", "removeRootTasksWithActivityTypes()")?;
        let _global = self.global_lock.enter_monitor();
        let _identity = BinderCallingIdentity::clear();
        let root = self.current_root_window_container()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        root.remove_dream_root_tasks_in_order(&mut |task| self.supervisor.remove_root_task(self, task))
    }

    /// IActivityTaskManager.removeTask on the attached Task first and the ordered RecentTasks fallback.
    pub fn remove_recent_task(&self, task_id: i32) -> Result<bool, CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::RemoveTasks,
            "android.permission.REMOVE_TASKS", "removeTask()")?;
        let _global = self.global_lock.enter_monitor();
        let _identity = BinderCallingIdentity::clear();
        let Some(task) = self.attached_or_recent_task(task_id)? else {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("removeTask: No task remove with id={task_id}"));
            return Ok(false);
        };
        if task.is_leaf_for_removal()? {
            self.supervisor.remove_task(self, task, true, true, "remove-task")?;
        } else {
            self.supervisor.remove_root_task(self, task)?;
        }
        Ok(true)
    }

    /// IActivityTaskManager.removeAllVisibleRecentTasks uses the same current-user/profile owner.
    pub fn remove_all_visible_recent_tasks(&self) -> Result<(), CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::RemoveTasks,
            "android.permission.REMOVE_TASKS", "removeAllVisibleRecentTasks()")?;
        let _global = self.global_lock.enter_monitor();
        let _identity = BinderCallingIdentity::clear();
        let user = self.current_user_id_for_keyguard()?;
        self.recent_tasks.remove_all_visible_tasks(self, user)
    }

    pub(in crate::native_activity_task_manager) fn attached_or_recent_task(&self, task_id: i32)
        -> Result<Option<Arc<dyn ActivityTaskStarterTask>>, CallbackFailure> {
        let root = self.current_root_window_container().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        Ok(root.attached_task_for_focus(task_id)?.or_else(|| self.recent_tasks.task_for_id(task_id)))
    }
}

impl ActivityTaskSupervisor {
    pub(super) fn remove_task_by_id(&self, service: &ActivityTaskManagerAuthority, task_id: i32,
        kill_process: bool, remove_from_recents: bool, reason: &str) -> Result<bool, CallbackFailure> {
        let Some(task) = service.attached_or_recent_task(task_id)? else {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("Request to remove task ignored for non-existent task {task_id}"));
            return Ok(false);
        };
        self.remove_task(service, task, kill_process, remove_from_recents, reason)?;
        Ok(true)
    }

    fn remove_root_task(&self, service: &ActivityTaskManagerAuthority, task: Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        task.in_surface_transaction_for_root_removal(&mut || {
            if task.recent_task_properties()?.windowing_mode == 2 {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "TaskSupervisor.removePinnedRootTask requires the original PiP lifecycle")));
            }
            for leaf in Arc::clone(&task).leaf_tasks_for_removal()? {
                self.remove_task(service, leaf, true, true, "remove-root-task")?;
            }
            Ok(())
        })
    }

    fn remove_task(&self, service: &ActivityTaskManagerAuthority, task: Arc<dyn ActivityTaskStarterTask>,
        kill_process: bool, remove_from_recents: bool, reason: &str) -> Result<(), CallbackFailure> {
        if task.in_remove_task()? { return Ok(()); }
        task.request_close_transition_for_removal()?;
        if kill_process { self.consume_stopping_activities(&task)?; }
        task.set_in_remove_task(true)?;
        let result = (|| {
            if let Some(pinned) = task.child_pinned_task_for_removal()? {
                self.remove_root_task(service, pinned)?;
            }
            Arc::clone(&task).remove_activities_for_recents(reason)?;
            self.clean_up_removed_task(service, &task, kill_process, remove_from_recents)?;
            service.clear_locked_task_for_finish()?;
            service.task_change_notifications.notify_task_stack_changed()?;
            if task.recent_task_properties()?.is_persistable { service.recent_tasks.flush_removed_task()?; }
            // Original public/removeAll entry uses SYSTEM_UID for the ASM task-clear suffix.
            Ok(())
        })();
        task.set_in_remove_task(false)?;
        result
    }

    fn consume_stopping_activities(&self, task: &Arc<dyn ActivityTaskStarterTask>) -> Result<(), CallbackFailure> {
        let count = self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let mut selected = Vec::new();
        for index in (0..count).rev() {
            let activity = self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if activity.task()?.is_some_and(|owner| Arc::ptr_eq(&owner, task)) {
                selected.push(self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(index));
            }
        }
        for activity in selected.into_iter().rev() { activity.stop_for_task_removal()?; }
        Ok(())
    }

    fn clean_up_removed_task(&self, service: &ActivityTaskManagerAuthority, task: &Arc<dyn ActivityTaskStarterTask>,
        kill_process: bool, remove_from_recents: bool) -> Result<(), CallbackFailure> {
        if remove_from_recents { service.recent_tasks.remove(Arc::clone(task))?; }
        let base = task.base_intent_for_removal()?;
        let component = base.as_ref().and_then(|base| base.value.component.clone());
        let (Some(base), Some(component)) = (base, component) else {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("No component for base intent of task: {}", task.launch_task_id()));
            return Ok(());
        };
        let am = service.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = task.recent_task_properties()?.user_id;
        let run = native_framework::native_handler_runtime::HandlerExecutor::new(&service.task_handler);
        match run.execute_fallible(move || am.clean_up_removed_task_services(user, &component, &base)) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(HandlerError::CallbackFailed(error)) => return Err(error),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if !kill_process { return Ok(()); }
        if task.wait_for_destroy_before_killing_processes()? && !task.kill_processes_on_destroyed()? {
            task.set_kill_processes_on_destroyed(true)?;
            let event = DestroyTimeout { service: self.service_for_sleep()?, task: Arc::clone(task) };
            let options = MessageOptions { what: KILL_TASK_PROCESSES_TIMEOUT,
                object_token: Some(task.removal_message_object()), ..MessageOptions::default() };
            match self.handler.typed(Arc::new(DestroyTimeoutDispatcher)).send_delayed(event,
                KILL_TASK_PROCESSES_TIMEOUT_MS, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => return Ok(()),
                Err(HandlerError::CallbackFailed(error)) => return Err(error),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        self.kill_task_processes_if_possible(service, task)
    }

    pub(super) fn complete_deferred_task_removal(&self, task: &Arc<dyn ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        self.handler.remove_messages_with_token(KILL_TASK_PROCESSES_TIMEOUT, Some(task.removal_message_object()))
            .map_err(CallbackFailure::new)?;
        let service = self.service_for_sleep()?;
        self.kill_task_processes_if_possible(&service, task)
    }

    fn kill_task_processes_if_possible(&self, service: &ActivityTaskManagerAuthority,
        task: &Arc<dyn ActivityTaskStarterTask>) -> Result<(), CallbackFailure> {
        task.set_kill_processes_on_destroyed(false)?;
        let Some(component) = task.base_intent_for_removal()?.and_then(|base| base.value.component) else {
            return Ok(());
        };
        let user = task.recent_task_properties()?.user_id;
        let id = task.launch_task_id();
        let processes: Vec<_> = service.process_names.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().flat_map(|uids| uids.values().cloned()).collect();
        let mut selected = Vec::new();
        for process in processes {
            if native_user_handle::get_user_id(process.uid()) != user
                || service.is_home_process(&process)
                || !process.owner().contains_package_for_removal(component.package_name()) { continue; }
            if !process.should_kill_process_for_removed_task(id)? || process.has_foreground_services() {
                return Ok(());
            }
            selected.push(process);
        }
        if selected.is_empty() { return Ok(()); }
        let am = service.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match native_framework::native_handler_runtime::HandlerExecutor::new(&service.task_handler)
            .execute_fallible(move || {
                let owners: Vec<_> = selected.iter().map(|process| process.owner().as_any()).collect();
                am.kill_processes_for_removed_task(&owners)
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
