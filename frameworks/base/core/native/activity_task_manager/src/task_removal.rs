// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IActivityTaskManager task removal transactions.
use super::ActivityTaskManager;
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, TransactionCode};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;

/// Original removeTask transaction number from the Android 14 AIDL.
pub const TRANSACTION_REMOVE_TASK: TransactionCode = FIRST_CALL_TRANSACTION + 21;
/// Original removeAllVisibleRecentTasks transaction from the Android 14 AIDL.
pub const TRANSACTION_REMOVE_ALL_VISIBLE_RECENT_TASKS: TransactionCode = FIRST_CALL_TRANSACTION + 22;
/// Same-process Task removal on the retained original owner, preserving Binder identity.
pub type LocalRemoveTaskFn = unsafe fn(*mut c_void, i32) -> Result<bool, CallbackFailure>;
/// Same-process clear-all on the original RecentTasks of the actual current user.
pub type LocalRemoveAllVisibleRecentTasksFn = unsafe fn(*mut c_void) -> Result<(), CallbackFailure>;

impl ActivityTaskManager {
    /// Original removeTask return reports whether ATMS found and removed the Task.
    pub fn remove_task(&self, task_id: i32) -> Result<bool, BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.remove_task)(local.context, task_id) }.map_err(local_failure);
        }
        self.transact_task_removal(TRANSACTION_REMOVE_TASK, |mut data| wire::write_int(&mut data, task_id),
            |reply| native_binder_death::proxy::read_int(reply) != 0)
    }

    /// Original removeAllVisibleRecentTasks, with no arguments to marshal.
    pub fn remove_all_visible_recent_tasks(&self) -> Result<(), BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.remove_all_visible_recent_tasks)(local.context) }.map_err(local_failure);
        }
        self.transact_task_removal(TRANSACTION_REMOVE_ALL_VISIBLE_RECENT_TASKS, |_| Ok(()), |_| ())
    }

    fn transact_task_removal<T>(&self, code: TransactionCode,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>,
        read: impl FnOnce(&BorrowedParcel<'_>) -> T) -> Result<T, BinderTransactionFailure> {
        let descriptor = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = wire::transact_with_descriptor(&self._binder, &descriptor, code, 0, true, write)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IActivityTaskManager task removal has no synchronous reply")),
        })?;
        let body = parcel.borrowed_ref();
        wire::read_exception(body)?;
        Ok(read(body))
    }
}

fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    BinderTransactionFailure { remote_exception: native_binder_death::is_remote_callback_failure(&failure), failure }
}
