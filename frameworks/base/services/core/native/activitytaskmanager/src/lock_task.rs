// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockTaskController-owned state guarded by ActivityTaskManager's sole global lock.

use crate::native_activity_task_manager::model::{LockTaskModeState, TaskHandle};
use std::collections::BTreeMap;

/// Ordered Task-reference chain plus DPC policy owned by LockTaskController.
#[derive(Default)]
pub(in crate::native_activity_task_manager) struct LockTaskState {
    locked_tasks: Vec<TaskHandle>,
    allowlisted_packages: BTreeMap<i32, Vec<String>>,
    features: BTreeMap<i32, u32>,
}

impl LockTaskState {
    /// LockTaskController.isActivityAllowed, using its live mode, features and per-user
    /// allowlist. The ActivityInfo launch mode is already privilege-normalized by the
    /// ActivityRecord constructor path; callers must do that normalization first.
    pub(in crate::native_activity_task_manager) fn is_activity_allowed(&self, mode: LockTaskModeState, user_id: i32,
        package: &str, launch_mode: i32) -> bool {
        const BLOCK_ACTIVITY_START_IN_TASK: u32 = 1 << 6;
        if mode != LockTaskModeState::Locked
            || self.features_for_user(user_id) & BLOCK_ACTIVITY_START_IN_TASK == 0 {
            return true;
        }
        match launch_mode {
            2 => true,  // LOCK_TASK_LAUNCH_MODE_ALWAYS
            1 => false, // LOCK_TASK_LAUNCH_MODE_NEVER
            _ => self.is_package_allowlisted(user_id, package),
        }
    }
    pub(in crate::native_activity_task_manager) fn is_empty(&self) -> bool {
        self.locked_tasks.is_empty()
    }

    pub(in crate::native_activity_task_manager) fn len(&self) -> usize {
        self.locked_tasks.len()
    }

    pub(in crate::native_activity_task_manager) fn contains(&self, task: TaskHandle) -> bool {
        self.locked_tasks.contains(&task)
    }

    pub(in crate::native_activity_task_manager) fn is_root(&self, task: TaskHandle) -> bool {
        self.locked_tasks.first().copied() == Some(task)
    }

    pub(in crate::native_activity_task_manager) fn root(&self) -> Option<TaskHandle> {
        self.locked_tasks.first().copied()
    }

    pub(in crate::native_activity_task_manager) fn ordered(&self) -> &[TaskHandle] {
        &self.locked_tasks
    }

    pub(in crate::native_activity_task_manager) fn ordered_snapshot(&self) -> Vec<TaskHandle> {
        self.locked_tasks.clone()
    }

    pub(in crate::native_activity_task_manager) fn add_if_absent(&mut self, task: TaskHandle) -> bool {
        if self.contains(task) {
            return false;
        }
        self.locked_tasks.push(task);
        true
    }

    pub(in crate::native_activity_task_manager) fn remove(&mut self, task: TaskHandle) -> bool {
        let Some(index) = self.locked_tasks.iter().position(|entry| *entry == task) else {
            return false;
        };
        self.locked_tasks.remove(index);
        true
    }

    pub(in crate::native_activity_task_manager) fn replace_allowlist(&mut self, user_id: i32, packages: Vec<String>) {
        self.allowlisted_packages.insert(user_id, packages);
    }

    pub(in crate::native_activity_task_manager) fn is_package_allowlisted(&self, user_id: i32, package_name: &str) -> bool {
        self.allowlisted_packages
            .get(&user_id)
            .map_or(false, |packages| {
                packages.iter().any(|package| package == package_name)
            })
    }

    pub(in crate::native_activity_task_manager) fn update_features(&mut self, user_id: i32, features: u32) -> bool {
        let old = self.features_for_user(user_id);
        if old == features {
            return false;
        }
        self.features.insert(user_id, features);
        true
    }

    pub(in crate::native_activity_task_manager) fn features_for_user(&self, user_id: i32) -> u32 {
        self.features.get(&user_id).copied().unwrap_or(0)
    }

    pub(in crate::native_activity_task_manager) fn violation(&self, task: TaskHandle, auth_allowlisted: bool) -> bool {
        if self.contains(task) {
            return false;
        }
        !(auth_allowlisted || self.is_empty())
    }

    pub(in crate::native_activity_task_manager) fn mode_matches_root_user<F>(
        &self,
        mode: LockTaskModeState,
        user_id: i32,
        mut task_user: F,
    ) -> bool
    where
        F: FnMut(TaskHandle) -> Option<i32>,
    {
        mode == LockTaskModeState::Locked && self.root().and_then(&mut task_user) == Some(user_id)
    }
}

#[cfg(target_os="android")]
impl LockTaskState {
    pub(in crate::native_activity_task_manager) fn anr_package_count(&self)->usize{self.allowlisted_packages.len()}
    pub(in crate::native_activity_task_manager) fn anr_package_line(&self,index:usize)->String {
        let (user,packages)=self.allowlisted_packages.iter().nth(index).expect("same Global SparseArray index");
        format!("  u{user}:[{}]",packages.join(", "))
    }
}
