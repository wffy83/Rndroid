// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/Task.java
// Copyright (C) 2006 The Android Open Source Project

//! Live API-34 Task/Activity container state owned by ActivityTaskManager.

use crate::native_activity_task_manager::model::{
    ActivityCreation, ActivityInterceptorTaskInfo, ActivityTaskManagerError, ActivityToken,
    LockTaskAuth, LockTaskLaunchMode, TaskCreation, TaskHandle,
};
use native_framework::native_intent::{ComponentName, Intent};
use std::collections::{BTreeMap, BTreeSet};

const SYSTEM_UID: u32 = 1_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::native_activity_task_manager) enum ActivityLifecycleState {
    Initializing,
    Resumed,
    Pausing,
    Destroying,
    Destroyed,
}

#[derive(Clone, Debug)]
pub(in crate::native_activity_task_manager) struct ActivityRecord {
    pub(in crate::native_activity_task_manager) task: TaskHandle,
    pub(in crate::native_activity_task_manager) package_name: String,
    pub(in crate::native_activity_task_manager) activity_name: String,
    pub(in crate::native_activity_task_manager) uid: u32,
    pub(in crate::native_activity_task_manager) intent: Intent,
    pub(in crate::native_activity_task_manager) lock_task_launch_mode: LockTaskLaunchMode,
    pub(in crate::native_activity_task_manager) relinquish_task_identity: bool,
    pub(in crate::native_activity_task_manager) finishing: bool,
    pub(in crate::native_activity_task_manager) state: ActivityLifecycleState,
}

#[derive(Debug)]
pub(in crate::native_activity_task_manager) struct TaskRecord {
    pub(in crate::native_activity_task_manager) handle: TaskHandle,
    pub(in crate::native_activity_task_manager) user_id: i32,
    pub(in crate::native_activity_task_manager) display_id: i32,
    pub(in crate::native_activity_task_manager) intent: Option<Intent>,
    pub(in crate::native_activity_task_manager) affinity_intent: Option<Intent>,
    pub(in crate::native_activity_task_manager) real_activity_package: Option<String>,
    pub(in crate::native_activity_task_manager) effective_uid: u32,
    pub(in crate::native_activity_task_manager) effectively_system_app: bool,
    pub(in crate::native_activity_task_manager) never_relinquish_identity: bool,
    pub(in crate::native_activity_task_manager) lock_task_auth: LockTaskAuth,
    pub(in crate::native_activity_task_manager) lock_task_uid: i32,
    pub(in crate::native_activity_task_manager) parent: Option<TaskHandle>,
    pub(in crate::native_activity_task_manager) children: Vec<TaskHandle>,
    pub(in crate::native_activity_task_manager) activities: Vec<ActivityToken>,
}

/// The Task/Activity portion of ATMS state. Its caller holds the sole ATMS global lock.
#[derive(Default)]
pub(in crate::native_activity_task_manager) struct TaskHierarchy {
    generations: BTreeMap<i32, u64>,
    next_task_id_for_user: BTreeMap<i32, i32>,
    next_activity_token: u64,
    tasks: BTreeMap<i32, TaskRecord>,
    activities: BTreeMap<ActivityToken, ActivityRecord>,
    root_task_order: BTreeMap<i32, Vec<TaskHandle>>,
    focused_root_task: BTreeMap<i32, TaskHandle>,
    display_order: Vec<i32>,
}

impl TaskHierarchy {
    pub(in crate::native_activity_task_manager) fn has_activity_on_display(&self, display_id: i32)
        -> Result<bool, ActivityTaskManagerError> {
        for activity in self.activities.values() {
            if self.task(activity.task)?.display_id == display_id { return Ok(true); }
        }
        Ok(false)
    }

    pub(in crate::native_activity_task_manager) fn create_task(
        &mut self,
        creation: TaskCreation,
    ) -> Result<TaskHandle, ActivityTaskManagerError> {
        if self.tasks.contains_key(&creation.task_id) {
            return Err(ActivityTaskManagerError::DuplicateTaskId(creation.task_id));
        }
        let generation = self
            .generations
            .entry(creation.task_id)
            .and_modify(|generation| *generation = generation.saturating_add(1))
            .or_insert(1);
        let handle = TaskHandle {
            task_id: creation.task_id,
            generation: *generation,
        };
        self.tasks.insert(
            creation.task_id,
            TaskRecord {
                handle,
                user_id: creation.user_id,
                display_id: creation.display_id,
                intent: creation.intent,
                affinity_intent: creation.affinity_intent,
                real_activity_package: creation.real_activity_package,
                effective_uid: creation.effective_uid,
                effectively_system_app: creation.effectively_system_app,
                never_relinquish_identity: creation.never_relinquish_identity,
                lock_task_auth: LockTaskAuth::Pinnable,
                lock_task_uid: -1,
                parent: None,
                children: Vec::new(),
                activities: Vec::new(),
            },
        );
        let roots = self.root_task_order.entry(creation.display_id).or_default();
        roots.push(handle);
        self.focused_root_task
            .entry(creation.display_id)
            .or_insert(handle);
        if !self.display_order.contains(&creation.display_id) {
            self.display_order.push(creation.display_id);
        }
        Ok(handle)
    }

    pub(in crate::native_activity_task_manager) fn create_next_task(
        &mut self,
        mut creation: TaskCreation,
    ) -> Result<TaskHandle, ActivityTaskManagerError> {
        const MAX_TASK_IDS_PER_USER: i32 = 100_000;
        let user_id = creation.user_id.max(0);
        let first = user_id.saturating_mul(MAX_TASK_IDS_PER_USER);
        let next = self.next_task_id_for_user.entry(user_id).or_insert(first);
        for _ in 0..MAX_TASK_IDS_PER_USER {
            let candidate = *next;
            *next = if candidate >= first.saturating_add(MAX_TASK_IDS_PER_USER - 1) {
                first
            } else {
                candidate + 1
            };
            if !self.tasks.contains_key(&candidate) {
                creation.task_id = candidate;
                return self.create_task(creation);
            }
        }
        Err(ActivityTaskManagerError::DuplicateTaskId(*next))
    }

    pub(in crate::native_activity_task_manager) fn allocate_activity_token(&mut self) -> ActivityToken {
        loop {
            self.next_activity_token = self.next_activity_token.wrapping_add(1).max(1);
            let token = ActivityToken(self.next_activity_token);
            if !self.activities.contains_key(&token) {
                return token;
            }
        }
    }

    pub(in crate::native_activity_task_manager) fn find_reusable_task(
        &self,
        user_id: i32,
        display_id: i32,
        intent: &Intent,
    ) -> Option<TaskHandle> {
        let component = intent.component.as_ref()?;
        self.tasks.values().rev().find_map(|task| {
            (task.user_id == user_id
                && task.display_id == display_id
                && task
                    .intent
                    .as_ref()
                    .and_then(|intent| intent.component.as_ref())
                    == Some(component))
            .then_some(task.handle)
        })
    }

    pub(in crate::native_activity_task_manager) fn top_non_finishing_activity(
        &self,
        handle: TaskHandle,
    ) -> Option<(ActivityToken, &ActivityRecord)> {
        let task = self.task(handle).ok()?;
        task.activities.iter().rev().find_map(|token| {
            self.activities
                .get(token)
                .filter(|activity| !activity.finishing)
                .map(|activity| (*token, activity))
        })
    }

    /// `Task.getTaskInfo()` fields read by PermissionPolicy's successful-launch callback.
    /// TaskInfoHelper walks top-to-bottom, counts non-finishing activities, and leaves
    /// baseActivity pointing at the bottom-most surviving ActivityRecord.
    pub(in crate::native_activity_task_manager) fn interceptor_task_info(
        &self,
        handle: TaskHandle,
    ) -> Result<ActivityInterceptorTaskInfo, ActivityTaskManagerError> {
        let task = self.task(handle)?;
        let mut base_activity = None;
        let mut num_activities = 0;
        for token in task.activities.iter().rev() {
            let Some(activity) = self.activities.get(token) else {
                continue;
            };
            if activity.finishing {
                continue;
            }
            num_activities += 1;
            base_activity = Some(ComponentName::new(
                activity.package_name.clone(),
                activity.activity_name.clone(),
            ));
        }
        let top = self.top_non_finishing_activity(handle);
        let base_intent = task.intent.as_ref().map_or_else(Intent::default, |source| {
            let mut filtered = source.clone_filter();
            filtered.flags = source.flags;
            filtered
        });
        Ok(ActivityInterceptorTaskInfo {
            task_id: handle.task_id,
            user_id: task.user_id,
            base_intent,
            base_activity,
            top_activity_name: top.map(|(_, activity)| activity.activity_name.clone()),
            num_activities,
            focused: self.is_focused_top_most(handle)?,
            visible: top.map_or(false, |(_, top)| {
                matches!(top.state, ActivityLifecycleState::Resumed | ActivityLifecycleState::Pausing)
            }),
            running: top.is_some(),
        })
    }

    pub(in crate::native_activity_task_manager) fn remove_activity_record(
        &mut self,
        token: ActivityToken,
    ) -> Result<(TaskHandle, bool), ActivityTaskManagerError> {
        let task = self.activity(token)?.task;
        self.activities.remove(&token);
        self.task_mut(task)?
            .activities
            .retain(|entry| *entry != token);
        let empty = self.task(task)?.activities.is_empty() && self.task(task)?.children.is_empty();
        Ok((task, empty))
    }

    pub(in crate::native_activity_task_manager) fn contains(&self, handle: TaskHandle) -> bool {
        self.tasks
            .get(&handle.task_id)
            .map_or(false, |task| task.handle == handle)
    }

    pub(in crate::native_activity_task_manager) fn current_handle(&self, task_id: i32) -> Option<TaskHandle> {
        self.tasks.get(&task_id).map(|task| task.handle)
    }

    pub(in crate::native_activity_task_manager) fn task(&self, handle: TaskHandle) -> Result<&TaskRecord, ActivityTaskManagerError> {
        self.tasks
            .get(&handle.task_id)
            .filter(|task| task.handle == handle)
            .ok_or(ActivityTaskManagerError::StaleTask(handle))
    }

    pub(in crate::native_activity_task_manager) fn task_mut(
        &mut self,
        handle: TaskHandle,
    ) -> Result<&mut TaskRecord, ActivityTaskManagerError> {
        self.tasks
            .get_mut(&handle.task_id)
            .filter(|task| task.handle == handle)
            .ok_or(ActivityTaskManagerError::StaleTask(handle))
    }

    pub(in crate::native_activity_task_manager) fn activity(
        &self,
        token: ActivityToken,
    ) -> Result<&ActivityRecord, ActivityTaskManagerError> {
        self.activities
            .get(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))
    }

    pub(in crate::native_activity_task_manager) fn attach_activity(
        &mut self,
        task_handle: TaskHandle,
        creation: ActivityCreation,
    ) -> Result<(), ActivityTaskManagerError> {
        if self.activities.contains_key(&creation.token) {
            return Err(ActivityTaskManagerError::DuplicateActivityToken(
                creation.token,
            ));
        }
        let task = self.task_mut(task_handle)?;
        if task.user_id != creation.user_id {
            return Err(ActivityTaskManagerError::UserMismatch);
        }
        if task.intent.is_none() {
            task.intent = Some(creation.intent.clone());
            task.real_activity_package = creation
                .intent
                .component
                .as_ref()
                .map(|component| component.package_name().to_owned())
                .or_else(|| Some(creation.package_name.clone()));
            task.effective_uid = creation.uid;
            task.never_relinquish_identity = !creation.relinquish_task_identity;
        }
        task.activities.push(creation.token);
        self.activities.insert(
            creation.token,
            ActivityRecord {
                task: task_handle,
                package_name: creation.package_name,
                activity_name: creation.activity_name,
                uid: creation.uid,
                intent: creation.intent,
                lock_task_launch_mode: creation.lock_task_launch_mode,
                relinquish_task_identity: creation.relinquish_task_identity,
                finishing: false,
                state: ActivityLifecycleState::Initializing,
            },
        );
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn update_task_identity_from_activity(
        &mut self,
        task_handle: TaskHandle,
        token: ActivityToken,
        override_intent: Option<Intent>,
    ) -> Result<(), ActivityTaskManagerError> {
        let activity = self.activity(token)?.clone();
        if activity.task != task_handle {
            return Err(ActivityTaskManagerError::UnknownActivity(token));
        }
        let task = self.task_mut(task_handle)?;
        let update_identity = task.intent.is_none()
            || (!task.never_relinquish_identity
                && (task.effective_uid == SYSTEM_UID
                    || task.effectively_system_app
                    || task.effective_uid == activity.uid));
        if update_identity {
            let intent = override_intent.unwrap_or_else(|| activity.intent.clone());
            task.real_activity_package = intent
                .component
                .as_ref()
                .map(|component| component.package_name().to_owned())
                .or(Some(activity.package_name));
            task.intent = Some(intent);
            task.effective_uid = activity.uid;
            task.never_relinquish_identity = !activity.relinquish_task_identity;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn attach_child_task(
        &mut self,
        parent: TaskHandle,
        child: TaskHandle,
        on_top: bool,
    ) -> Result<(), ActivityTaskManagerError> {
        if parent == child {
            return Err(ActivityTaskManagerError::TaskNestingCycle);
        }
        let parent_user = self.task(parent)?.user_id;
        let child_user = self.task(child)?.user_id;
        if parent_user != child_user {
            return Err(ActivityTaskManagerError::UserMismatch);
        }
        let mut cursor = Some(parent);
        while let Some(handle) = cursor {
            if handle == child {
                return Err(ActivityTaskManagerError::TaskNestingCycle);
            }
            cursor = self.task(handle)?.parent;
        }

        let old_parent = self.task(child)?.parent;
        if old_parent == Some(parent) {
            let children = &mut self.task_mut(parent)?.children;
            children.retain(|entry| *entry != child);
            if on_top {
                children.push(child);
            } else {
                children.insert(0, child);
            }
            return Ok(());
        }
        let old_display = self.task(child)?.display_id;
        if let Some(old_parent) = old_parent {
            self.task_mut(old_parent)?
                .children
                .retain(|entry| *entry != child);
        } else {
            if let Some(roots) = self.root_task_order.get_mut(&old_display) {
                roots.retain(|entry| *entry != child);
            }
            self.repair_display_focus(old_display, Some(child));
        }
        self.task_mut(child)?.parent = Some(parent);
        self.update_subtree_display(child, self.task(parent)?.display_id)?;
        let children = &mut self.task_mut(parent)?.children;
        if !children.contains(&child) {
            if on_top {
                children.push(child);
            } else {
                children.insert(0, child);
            }
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn detach_child_task(
        &mut self,
        child: TaskHandle,
    ) -> Result<(), ActivityTaskManagerError> {
        let parent = self.task(child)?.parent;
        let Some(parent) = parent else {
            return Ok(());
        };
        self.task_mut(parent)?
            .children
            .retain(|entry| *entry != child);
        self.task_mut(child)?.parent = None;
        let display_id = self.task(child)?.display_id;
        self.root_task_order
            .entry(display_id)
            .or_default()
            .push(child);
        if !self.display_order.contains(&display_id) {
            self.display_order.push(display_id);
        }
        Ok(())
    }

    fn repair_display_focus(&mut self, display_id: i32, removed: Option<TaskHandle>) {
        if removed.is_some()
            && self.focused_root_task.get(&display_id).copied() != removed
            && self
                .root_task_order
                .get(&display_id)
                .map_or(false, |roots| !roots.is_empty())
        {
            return;
        }
        if let Some(next) = self
            .root_task_order
            .get(&display_id)
            .and_then(|roots| roots.last().copied())
        {
            self.focused_root_task.insert(display_id, next);
        } else {
            self.focused_root_task.remove(&display_id);
            self.root_task_order.remove(&display_id);
            self.display_order.retain(|entry| *entry != display_id);
        }
    }

    fn update_subtree_display(
        &mut self,
        handle: TaskHandle,
        display_id: i32,
    ) -> Result<(), ActivityTaskManagerError> {
        let children = self.task(handle)?.children.clone();
        self.task_mut(handle)?.display_id = display_id;
        for child in children {
            self.update_subtree_display(child, display_id)?;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn root_of(
        &self,
        handle: TaskHandle,
    ) -> Result<TaskHandle, ActivityTaskManagerError> {
        let mut current = handle;
        while let Some(parent) = self.task(current)?.parent {
            current = parent;
        }
        Ok(current)
    }

    pub(in crate::native_activity_task_manager) fn top_most_task(
        &self,
        handle: TaskHandle,
    ) -> Result<TaskHandle, ActivityTaskManagerError> {
        let mut current = handle;
        while let Some(child) = self.task(current)?.children.last().copied() {
            current = child;
        }
        Ok(current)
    }

    pub(in crate::native_activity_task_manager) fn is_focused_top_most(
        &self,
        handle: TaskHandle,
    ) -> Result<bool, ActivityTaskManagerError> {
        self.task(handle)?;
        let display_id = self.task(handle)?.display_id;
        let root = self
            .focused_root_task
            .get(&display_id)
            .copied()
            .or_else(|| {
                self.root_task_order
                    .get(&display_id)
                    .and_then(|roots| roots.last().copied())
            });
        match root {
            Some(root) => Ok(self.top_most_task(root)? == handle),
            None => Ok(false),
        }
    }

    pub(in crate::native_activity_task_manager) fn move_task_root_to_front(
        &mut self,
        handle: TaskHandle,
    ) -> Result<(), ActivityTaskManagerError> {
        let root = self.root_of(handle)?;
        let display_id = self.task(root)?.display_id;
        let roots = self.root_task_order.entry(display_id).or_default();
        roots.retain(|entry| *entry != root);
        roots.push(root);
        self.focused_root_task.insert(display_id, root);
        self.display_order.retain(|entry| *entry != display_id);
        self.display_order.push(display_id);
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn top_running_task(&self) -> Option<TaskHandle> {
        let mut seen = BTreeSet::new();
        for display_id in self.display_order.iter().rev() {
            let focused = self.focused_root_task.get(display_id).copied();
            let roots = focused.into_iter().chain(
                self.root_task_order
                    .get(display_id)
                    .into_iter()
                    .flat_map(|roots| roots.iter().rev().copied()),
            );
            for root in roots {
                if !seen.insert(root) || !self.contains(root) {
                    continue;
                }
                let Ok(top) = self.top_most_task(root) else {
                    continue;
                };
                let has_running_activity = self.task(top).map_or(false, |task| {
                    task.activities.iter().any(|token| {
                        self.activities
                            .get(token)
                            .map_or(false, |activity| !activity.finishing)
                    })
                });
                if has_running_activity {
                    return Some(top);
                }
            }
        }
        None
    }

    pub(in crate::native_activity_task_manager) fn all_handles(&self) -> Vec<TaskHandle> {
        self.tasks.values().map(|task| task.handle).collect()
    }

    /// Mechanical `RecentTasks.onLockTaskModeStateChanged(LOCKED)` over the live Task objects.
    ///
    /// RecentTasks and Task share identity under `mGlobalLock`; keeping this mutation here avoids
    /// a copied task-list authority. Children are removed before parents, as TaskSupervisor does.
    pub(in crate::native_activity_task_manager) fn remove_non_allowlisted_tasks_for_user(
        &mut self,
        user_id: i32,
    ) -> Result<(), ActivityTaskManagerError> {
        let roots = self
            .tasks
            .values()
            .filter(|task| {
                task.parent.is_none()
                    && task.user_id == user_id
                    && !task.lock_task_auth.is_allowlisted()
            })
            .map(|task| task.handle)
            .collect::<Vec<_>>();
        for root in roots {
            for task in self.subtree_postorder(root)? {
                self.remove_task_record(task)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn root_activity(&self, handle: TaskHandle) -> Option<&ActivityRecord> {
        let task = self.task(handle).ok()?;
        task.activities.iter().find_map(|token| {
            self.activities
                .get(token)
                .filter(|activity| !activity.finishing)
        })
    }

    pub(in crate::native_activity_task_manager) fn base_package_name(
        &self,
        handle: TaskHandle,
    ) -> Result<String, ActivityTaskManagerError> {
        self.task(handle)?;
        let mut current = handle;
        loop {
            let task = self.task(current)?;
            if let Some(intent) = task.intent.as_ref().or(task.affinity_intent.as_ref()) {
                return Ok(intent
                    .component
                    .as_ref()
                    .map(|component| component.package_name().to_owned())
                    .unwrap_or_default());
            }
            match task.children.last().copied() {
                Some(child) => current = child,
                None => return Ok(String::new()),
            }
        }
    }

    pub(in crate::native_activity_task_manager) fn task_intent_package(
        &self,
        handle: TaskHandle,
    ) -> Result<Option<String>, ActivityTaskManagerError> {
        let task = self.task(handle)?;
        let Some(intent) = &task.intent else {
            return Ok(None);
        };
        let component = intent
            .component
            .as_ref()
            .ok_or(ActivityTaskManagerError::MissingTaskComponent(handle))?;
        Ok(Some(component.package_name().to_owned()))
    }

    pub(in crate::native_activity_task_manager) fn set_lock_task_auth(
        &mut self,
        handle: TaskHandle,
        auth: LockTaskAuth,
    ) -> Result<(), ActivityTaskManagerError> {
        self.task_mut(handle)?.lock_task_auth = auth;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn set_lock_task_uid(
        &mut self,
        handle: TaskHandle,
        uid: i32,
    ) -> Result<(), ActivityTaskManagerError> {
        self.task_mut(handle)?.lock_task_uid = uid;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn clear_activities_for_reuse(
        &mut self,
        handle: TaskHandle,
    ) -> Result<(), ActivityTaskManagerError> {
        let tokens = std::mem::take(&mut self.task_mut(handle)?.activities);
        for token in tokens {
            self.activities.remove(&token);
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn mark_activity_finishing(
        &mut self,
        token: ActivityToken,
    ) -> Result<TaskHandle, ActivityTaskManagerError> {
        let task_handle = self.activity(token)?.task;
        self.activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?
            .finishing = true;
        Ok(task_handle)
    }

    pub(in crate::native_activity_task_manager) fn mark_activity_resumed(
        &mut self,
        token: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let activity = self
            .activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?;
        if activity.state != ActivityLifecycleState::Initializing {
            return Err(ActivityTaskManagerError::InvalidActivityLifecycle(token));
        }
        activity.state = ActivityLifecycleState::Resumed;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn begin_finish_transition(
        &mut self,
        token: ActivityToken,
    ) -> Result<ActivityLifecycleState, ActivityTaskManagerError> {
        let activity = self
            .activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?;
        activity.state = match activity.state {
            ActivityLifecycleState::Resumed => ActivityLifecycleState::Pausing,
            ActivityLifecycleState::Initializing | ActivityLifecycleState::Pausing => {
                ActivityLifecycleState::Destroying
            }
            ActivityLifecycleState::Destroying | ActivityLifecycleState::Destroyed => {
                return Err(ActivityTaskManagerError::InvalidActivityLifecycle(token))
            }
        };
        Ok(activity.state)
    }

    pub(in crate::native_activity_task_manager) fn activity_paused(
        &mut self,
        token: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let activity = self
            .activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?;
        if activity.state != ActivityLifecycleState::Pausing {
            return Err(ActivityTaskManagerError::InvalidActivityLifecycle(token));
        }
        activity.state = ActivityLifecycleState::Destroying;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn activity_destroyed(
        &mut self,
        token: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        let activity = self
            .activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?;
        if activity.state != ActivityLifecycleState::Destroying {
            return Err(ActivityTaskManagerError::InvalidActivityLifecycle(token));
        }
        activity.state = ActivityLifecycleState::Destroyed;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn force_activity_destroying(
        &mut self,
        token: ActivityToken,
    ) -> Result<(), ActivityTaskManagerError> {
        self.activities
            .get_mut(&token)
            .ok_or(ActivityTaskManagerError::UnknownActivity(token))?
            .state = ActivityLifecycleState::Destroying;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn subtree_postorder(
        &self,
        handle: TaskHandle,
    ) -> Result<Vec<TaskHandle>, ActivityTaskManagerError> {
        self.task(handle)?;
        fn collect(
            hierarchy: &TaskHierarchy,
            handle: TaskHandle,
            output: &mut Vec<TaskHandle>,
        ) -> Result<(), ActivityTaskManagerError> {
            for child in hierarchy.task(handle)?.children.clone() {
                collect(hierarchy, child, output)?;
            }
            output.push(handle);
            Ok(())
        }
        let mut output = Vec::new();
        collect(self, handle, &mut output)?;
        Ok(output)
    }

    pub(in crate::native_activity_task_manager) fn remove_task_record(
        &mut self,
        handle: TaskHandle,
    ) -> Result<(), ActivityTaskManagerError> {
        let task = self.task(handle)?;
        if !task.children.is_empty() {
            return Err(ActivityTaskManagerError::TaskNestingCycle);
        }
        let parent = task.parent;
        let activities = task.activities.clone();
        let display_id = task.display_id;
        if let Some(parent) = parent {
            self.task_mut(parent)?
                .children
                .retain(|entry| *entry != handle);
        } else if let Some(roots) = self.root_task_order.get_mut(&display_id) {
            roots.retain(|entry| *entry != handle);
        }
        for token in activities {
            self.activities.remove(&token);
        }
        self.tasks.remove(&handle.task_id);
        self.repair_display_focus(display_id, Some(handle));
        Ok(())
    }
}
