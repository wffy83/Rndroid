// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Binder boundary for the Android 14 RollbackManager owner.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use crate::runtime::{
    RollbackEffects, RollbackEnvironment, RollbackRuntime, RollbackScheduler, DUMP,
    MANAGE_ROLLBACKS, TEST_MANAGE_ROLLBACKS,
};
use crate::health::RollbackHealthObserver;
use crate::persistence::RollbackStore;
use crate::state::VersionedPackage;
use binder::{BinderFeatures, ExceptionCode, Interface, Status, StatusCode, Strong};
use native_binder_process::BinderTransactionContext;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackManager::{BnNativeRollbackManager, INativeRollbackManager};
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackStatusCallback::INativeRollbackStatusCallback;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeRollbackInfo::NativeRollbackInfo;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeVersionedPackage::NativeVersionedPackage;
use std::sync::Arc;
use std::{ffi::CStr, fs::File, io::Write};

const SYSTEM_UID: i32 = 1_000;

pub(crate) struct NativeRollbackManagerService {
    runtime: Arc<RollbackRuntime>,
    effects: Arc<dyn RollbackEffects>,
}

impl NativeRollbackManagerService {
    pub(crate) fn from_store(
        store: Arc<RollbackStore>,
        scheduler: Arc<dyn RollbackScheduler>,
        health_scheduler: Arc<dyn RollbackScheduler>,
        environment: Arc<dyn RollbackEnvironment>,
        effects: Arc<dyn RollbackEffects>,
        health: Arc<RollbackHealthObserver>,
    ) -> Result<Self, String> {
        Ok(Self {
            runtime: RollbackRuntime::from_store(
                store,
                scheduler,
                health_scheduler,
                environment,
                effects.clone(),
                health,
            )?,
            effects,
        })
    }

    pub(crate) fn into_binder(self) -> Strong<dyn INativeRollbackManager> {
        BnNativeRollbackManager::new_binder(self, BinderFeatures::default())
    }

    /// In-process system_server handle for PackageInstaller, Package, User, and Watchdog hosts.
    /// These owners must call the Rust authority directly rather than route local lifecycle events
    /// through the Binder facade.
    pub(crate) fn local_runtime(&self) -> Arc<RollbackRuntime> {
        self.runtime.clone()
    }

    fn transaction(&self) -> BinderTransactionContext {
        BinderTransactionContext::capture()
    }

    fn enforce_manage(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        let uid = binder_uid(transaction)?;
        let pid = transaction.calling_pid();
        let manage = self
            .effects
            .has_permission(uid, pid, MANAGE_ROLLBACKS)
            .unwrap_or(false);
        let test = self
            .effects
            .has_permission(uid, pid, TEST_MANAGE_ROLLBACKS)
            .unwrap_or(false);
        if manage || test {
            Ok(())
        } else {
            Err(security(
                "requires MANAGE_ROLLBACKS or TEST_MANAGE_ROLLBACKS",
            ))
        }
    }

    fn enforce_test(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        let uid = binder_uid(transaction)?;
        let pid = transaction.calling_pid();
        if self
            .effects
            .has_permission(uid, pid, TEST_MANAGE_ROLLBACKS)
            .unwrap_or(false)
        {
            Ok(())
        } else {
            Err(security("requires TEST_MANAGE_ROLLBACKS"))
        }
    }

    fn enforce_system(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        match binder_uid(transaction)? {
            SYSTEM_UID => Ok(()),
            _ => Err(security("may only be called by the system")),
        }
    }
}

impl Interface for NativeRollbackManagerService {
    fn dump(&self, file: &File, _args: &[&CStr]) -> Result<(), StatusCode> {
        let transaction = self.transaction();
        let uid = i32::try_from(transaction.calling_uid()).map_err(|_| StatusCode::BAD_VALUE)?;
        let pid = transaction.calling_pid();
        let allowed = self.effects.has_permission(uid, pid, DUMP).unwrap_or(false);
        let mut output = file;
        if !allowed {
            writeln!(
                output,
                "Permission Denial: can't dump RollbackManager from pid={pid}, uid={uid}"
            )
            .map_err(|_| StatusCode::FAILED_TRANSACTION)?;
            return Ok(());
        }
        for line in self
            .runtime
            .dump_lines()
            .map_err(|_| StatusCode::FAILED_TRANSACTION)?
        {
            writeln!(output, "{line}").map_err(|_| StatusCode::FAILED_TRANSACTION)?;
        }
        Ok(())
    }
}

impl INativeRollbackManager for NativeRollbackManagerService {
    fn r#getAvailableRollbacks(&self) -> binder::Result<Vec<NativeRollbackInfo>> {
        let transaction = self.transaction();
        self.enforce_manage(&transaction)?;
        self.runtime.available().map_err(illegal_state)
    }

    fn r#getRecentlyCommittedRollbacks(&self) -> binder::Result<Vec<NativeRollbackInfo>> {
        let transaction = self.transaction();
        self.enforce_manage(&transaction)?;
        self.runtime.committed().map_err(illegal_state)
    }

    fn r#commitRollback(
        &self,
        rollback_id: i32,
        cause_packages: &[NativeVersionedPackage],
        caller_package_name: &str,
        status_callback: &Strong<dyn INativeRollbackStatusCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.enforce_manage(&transaction)?;
        let uid = binder_uid(&transaction)?;
        self.effects
            .check_package(uid, caller_package_name)
            .map_err(security)?;
        self.runtime
            .commit(
                rollback_id,
                cause_packages
                    .iter()
                    .map(VersionedPackage::from_aidl)
                    .collect(),
                caller_package_name.to_owned(),
                status_callback.clone(),
            )
            .map_err(illegal_state)
    }

    fn r#snapshotAndRestoreUserData(
        &self,
        package_name: &str,
        user_ids: &[i32],
        app_id: i32,
        _ce_data_inode: i64,
        se_info: &str,
        token: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.enforce_system(&transaction)?;
        self.runtime
            .snapshot_and_restore(
                package_name.to_owned(),
                user_ids.to_vec(),
                app_id,
                se_info.to_owned(),
                token,
            )
            .map_err(illegal_state)
    }

    fn r#notifyStagedSession(&self, parent_session_id: i32) -> binder::Result<i32> {
        let transaction = self.transaction();
        self.enforce_system(&transaction)?;
        self.runtime
            .notify_staged(parent_session_id)
            .map_err(illegal_state)
    }

    fn r#reloadPersistedData(&self) -> binder::Result<()> {
        let transaction = self.transaction();
        self.enforce_test(&transaction)?;
        self.runtime.reload().map_err(illegal_state)
    }

    fn r#expireRollbackForPackage(&self, package_name: &str) -> binder::Result<()> {
        let transaction = self.transaction();
        self.enforce_test(&transaction)?;
        self.runtime
            .expire_package(package_name.to_owned(), "Expired by API".to_owned())
            .map_err(illegal_state)
    }

    fn r#blockRollbackManager(&self, millis: i64) -> binder::Result<()> {
        let transaction = self.transaction();
        self.enforce_test(&transaction)?;
        self.runtime.block_owner(millis).map_err(illegal_state)
    }
}

fn binder_uid(transaction: &BinderTransactionContext) -> binder::Result<i32> {
    i32::try_from(transaction.calling_uid())
        .map_err(|_| illegal_state("Binder UID outside Android signed range"))
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
