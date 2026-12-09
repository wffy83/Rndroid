// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ATMS permission/identity/global-lock wrapper for getRootTaskInfo.
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::{native_activity_task_manager_framework::root_task_info::RootTaskInfo,
    native_handler_runtime::CallbackFailure};
use std::sync::Arc;
impl ActivityTaskManagerAuthority{
    /// Original getRootTaskInfo with task permission, cleared calling identity and the global lock.
    pub fn get_root_task_info(&self,mode:i32,kind:i32)->Result<Option<Arc<RootTaskInfo>>,CallbackFailure>{
        self.enforce_task_permission("getRootTaskInfo()")?;
        let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global=self.global_lock.enter_monitor();
        self.root_for_task_organizer()?.get_root_task_info(mode,kind)
    }
    /// Original unhandledBack: permission before lock, then cleared Binder identity
    /// through the same focused Task/ActivityRecord finish chain, including failure.
    pub fn unhandled_back(&self)->Result<(),CallbackFailure>{
        let am=self.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        am.enforce_calling_permission("android.permission.FORCE_BACK", "unhandledBack()")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let _global=self.global_lock.enter_monitor();
        let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        if let Some(task)=self.root_for_task_organizer()?.top_display_focused_root_task_for_launch()?{
            task.unhandled_back()?;
        }
        Ok(())
    }

}
