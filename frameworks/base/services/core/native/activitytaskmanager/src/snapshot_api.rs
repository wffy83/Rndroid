// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IActivityTaskManager task-snapshot entry points. WMS owns capture and storage.

use super::{ActivityTaskManagerAuthority, ActivityTaskManagerError, ActivityTaskPermission, CallerIdentity};
use native_framework::{
    native_activity_task_manager_framework::task_snapshot::TaskSnapshot,
    native_binder_process::{BinderCallingIdentity, BinderTransactionContext},
    native_handler_runtime::CallbackFailure, native_log_output,
};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

impl ActivityTaskManagerAuthority {
    pub(in crate::native_activity_task_manager) fn enforce_task_binder_permission(&self, permission: ActivityTaskPermission,
        permission_name: &str, method: &str) -> Result<(), CallbackFailure> {
        let transaction = BinderTransactionContext::capture();
        let caller = CallerIdentity { uid: transaction.calling_uid(), pid: transaction.calling_pid() };
        if self.permissions.has_permission(caller, permission)
            .map_err(|error| CallbackFailure::new(std::io::Error::other(error)))? {
            return Ok(());
        }
        let message = format!("Permission Denial: {method} from pid={}, uid={} requires {permission_name}",
            caller.pid, caller.uid);
        native_log_output::warning(native_log_output::SYSTEM, "ActivityTaskManager", &message);
        Err(native_throwable_sdk::security_message(Some(&message.to_utf16_vec())))
    }

    pub(in crate::native_activity_task_manager) fn get_task_snapshot(&self, id: i32, low_resolution: bool, take_if_needed: bool)
        -> Result<Option<Arc<TaskSnapshot>>, CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::ReadFrameBuffer,
            "android.permission.READ_FRAME_BUFFER", "getTaskSnapshot()")?;
        let _identity = BinderCallingIdentity::clear();
        let (task, wm) = {
            let _lock = self.global_lock.enter_monitor();
            let Some(task) = self.attached_or_recent_task(id)? else {
                native_log_output::warning(native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("getTaskSnapshot: taskId={id} not found"));
                return Ok(None);
            };
            let wm = self.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?
                .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (task, wm)
        };
        // Disk loads happen with no global monitor. Retain the selected task for user identity.
        let user = task.recent_task_properties()?.user_id;
        let snapshot = wm.read_task_snapshot(id, user, low_resolution)?;
        if snapshot.is_none() && take_if_needed { return self.take_task_snapshot(id, false); }
        Ok(snapshot)
    }

    pub(in crate::native_activity_task_manager) fn take_task_snapshot(&self, id: i32, update_cache: bool)
        -> Result<Option<Arc<TaskSnapshot>>, CallbackFailure> {
        self.enforce_task_binder_permission(ActivityTaskPermission::ReadFrameBuffer,
            "android.permission.READ_FRAME_BUFFER", "takeTaskSnapshot()")?;
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.global_lock.enter_monitor();
        if let Some(task) = self.attached_or_recent_task(id)? {
            if task.is_visible_for_snapshot()? {
                return task.take_task_snapshot(update_cache);
            }
        }
        native_log_output::warning(native_log_output::SYSTEM, "ActivityTaskManager",
            &format!("takeTaskSnapshot: taskId={id} not found or not visible"));
        Ok(None)
    }
}
