// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 IActivityTaskManager.getTasks and its RunningTaskInfo list.
use crate::native_activity_task_manager_framework::{task_info_parcel, task_organizer::RunningTaskInfo, ActivityTaskManager};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION};
use native_binder_failure_sdk::{self as wire, status_to_callback_failure};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// IActivityTaskManager.getTasks immediately follows removeAllVisibleRecentTasks.
pub const TRANSACTION_GET_TASKS: u32 = FIRST_CALL_TRANSACTION + 23;

/// Arguments of the four-argument ActivityTaskManager.getTasks overload.
#[derive(Clone, Copy)]
pub struct RunningTasksQuery {
    /// Maximum number of returned leaf tasks.
    pub maximum: i32,
    /// Limit to tasks eligible to appear in Recents, including Home and Recents.
    pub filter_only_visible_recents: bool,
    /// Preserve the original base Intent extras in each snapshot.
    pub keep_intent_extra: bool,
    /// One display ID, or INVALID_DISPLAY for the entire root.
    pub display_id: i32,
}

impl RunningTasksQuery {
    /// Read the four arguments of the original AIDL transaction.
    pub fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let read = || parcel.read::<i32>().map_err(|status| status_to_callback_failure(status.into()));
        Ok(Self {
            maximum: read()?,
            filter_only_visible_recents: read()? != 0,
            keep_intent_extra: read()? != 0,
            display_id: read()?,
        })
    }

    fn write(self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        for argument in [
            self.maximum,
            i32::from(self.filter_only_visible_recents),
            i32::from(self.keep_intent_extra),
            self.display_id,
        ] {
            parcel.write(&argument).map_err(|status| status_to_callback_failure(status.into()))?;
        }
        Ok(())
    }
}

/// The original service implementation when the Binder receiver lives in this process.
pub type LocalRunningTasksFn = unsafe fn(
    *mut std::ffi::c_void,
    RunningTasksQuery,
) -> Result<Vec<Arc<RunningTaskInfo>>, CallbackFailure>;

/// AIDL's typed list with PARCELABLE_WRITE_RETURN_VALUE set for each item.
pub fn write_reply(
    parcel: &mut BorrowedParcel<'_>,
    tasks: &[Arc<RunningTaskInfo>],
) -> Result<(), CallbackFailure> {
    wire::write_no_exception_status(parcel).map_err(status_to_callback_failure)?;
    let count = i32::try_from(tasks.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    parcel.write(&count).map_err(|status| status_to_callback_failure(status.into()))?;
    for task in tasks {
        parcel.write(&1i32).map_err(|status| status_to_callback_failure(status.into()))?;
        task_info_parcel::write(task, parcel, 1)?;
    }
    Ok(())
}

fn read_list(parcel: &BorrowedParcel<'_>) -> Result<Vec<Arc<RunningTaskInfo>>, CallbackFailure> {
    let count = parcel.read::<i32>().map_err(|status| status_to_callback_failure(status.into()))?;
    if count < 0 {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    let mut tasks = Vec::new();
    for _ in 0..count {
        let task = task_info_parcel::read_typed(parcel)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        tasks.push(task);
    }
    Ok(tasks)
}

impl ActivityTaskManager {
    /// Same service Singleton, preserving the local call's identity and the
    /// remote call's rethrowFromSystemServer exception semantics.
    pub fn get_tasks(
        &self,
        query: RunningTasksQuery,
    ) -> Result<Vec<Arc<RunningTaskInfo>>, CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.running_tasks)(local.context, query) };
        }
        self.get_remote_tasks(query).map_err(|original| {
            if native_binder_death::is_remote_callback_failure(&original) {
                wire::rethrow_callback_failure_from_system_server(original)
            } else {
                original
            }
        })
    }

    fn get_remote_tasks(
        &self,
        query: RunningTasksQuery,
    ) -> Result<Vec<Arc<RunningTaskInfo>>, CallbackFailure> {
        let descriptor: Vec<_> = "android.app.IActivityTaskManager".encode_utf16().collect();
        let reply = wire::transact_with_descriptor(
            &self._binder,
            &descriptor,
            TRANSACTION_GET_TASKS,
            0,
            true,
            |mut parcel| query.write(&mut parcel),
        )
        .map_err(|original| original.failure)?;
        let parcel = reply.parcel.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .borrowed_ref();
        wire::read_exception(parcel).map_err(|original| original.failure)?;
        read_list(parcel)
    }
}
