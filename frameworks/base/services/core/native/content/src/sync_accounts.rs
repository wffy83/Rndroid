// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncManager's AccountManagerInternal permission callback. Account state, access decisions
//! and callback scheduling remain in the existing AccountManagerService owner.

use crate::native_account_state::{Account, AppPermissionChangeListener};
use crate::native_account_service::NativeAccountLocalService;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Parameters of the constructor-installed callback's original scheduleSync invocation.
/// Authority, extras and callingPackage are null on this one source path.
pub struct AccountAccessSyncRequest {
    pub account: Account,
    pub user_id: i32,
    pub reason: i32,
    pub target_sync_state: i32,
    pub sync_exemption: i32,
    pub calling_uid: u32,
    pub calling_pid: i32,
}

pub trait SyncAccountAccessScheduling: Send + Sync {
    fn schedule_account_access_sync(
        &self,
        request: AccountAccessSyncRequest,
    ) -> Result<(), CallbackFailure>;
}

struct PermissionListener {
    accounts: NativeAccountLocalService,
    manager: Arc<dyn SyncAccountAccessScheduling>,
}

impl AppPermissionChangeListener for PermissionListener {
    fn on_app_permission_changed(
        &self,
        account: &Account,
        uid: u32,
    ) -> Result<(), CallbackFailure> {
        // Account's original Handler posted this Runnable. Do not clear Binder identity,
        // substitute a system UID, move this access decision onto SyncHandler or catch it.
        if self.accounts.has_account_access(account, uid).map_err(CallbackFailure::new)? {
            self.manager
                .schedule_account_access_sync(AccountAccessSyncRequest {
                    account: account.clone(),
                    user_id: native_framework::native_user_handle::get_user_id(uid as i32),
                    reason: -2,           // SyncOperation.REASON_ACCOUNTS_UPDATED
                    target_sync_state: 3, // AuthorityInfo.SYNCABLE_NO_ACCOUNT_ACCESS
                    sync_exemption: 0,    // ContentResolver.SYNC_EXEMPTION_NONE
                    calling_uid: native_framework::native_process_uid::my_uid() as u32,
                    calling_pid: -2,
                })?;
        }
        Ok(())
    }
}

/// Called at the original constructor location, after all Context manager lookups and before
/// IBatteryStats lookup/WakeLock construction. Account's CopyOnWriteArrayList-equivalent owner
/// retains the listener even if the later SyncManager constructor fails; there is no rollback.
pub fn register_account_permission_listener(
    accounts: NativeAccountLocalService,
    manager: Arc<dyn SyncAccountAccessScheduling>,
) {
    let listener = Arc::new(PermissionListener {
        accounts: accounts.clone(),
        manager,
    });
    accounts.add_app_permission_change_listener(listener);
}
