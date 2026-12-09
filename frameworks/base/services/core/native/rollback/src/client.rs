// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for the RollbackManager owner Binder.

use crate::ROLLBACK_SERVICE_NAME;
use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackManager::INativeRollbackManager;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackStatusCallback::INativeRollbackStatusCallback;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeRollbackInfo::NativeRollbackInfo;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeVersionedPackage::NativeVersionedPackage;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct Connection {
    id: u64,
    service: Strong<dyn INativeRollbackManager>,
    death: Option<DeathRecipient>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut death) = self.death.take() {
            let mut binder = self.service.as_binder();
            let _ = binder.unlink_to_death(&mut death);
        }
    }
}

struct ClientInner {
    service_name: Option<&'static str>,
    connection: Mutex<Option<Connection>>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct NativeRollbackManagerClient {
    inner: Arc<ClientInner>,
}

impl NativeRollbackManagerClient {
    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(ROLLBACK_SERVICE_NAME),
                connection: Mutex::new(None),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn new(service: Strong<dyn INativeRollbackManager>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connection: Mutex::new(Some(Connection {
                    id: 0,
                    service,
                    death: None,
                })),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    fn connection(&self) -> MutexGuard<'_, Option<Connection>> {
        self.inner
            .connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeRollbackManager>> {
        if let Some(connection) = self.connection().as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeRollbackManager>(name)?;
        self.install(service)
    }

    fn install(
        &self,
        service: Strong<dyn INativeRollbackManager>,
    ) -> binder::Result<Strong<dyn INativeRollbackManager>> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let mut death = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else { return };
                let mut connection = inner
                    .connection
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let stale = if connection.as_ref().map(|item| item.id) == Some(id) {
                    connection.take()
                } else {
                    None
                };
                drop(connection);
                drop(stale);
            });
            binder.link_to_death(&mut recipient)?;
            Some(recipient)
        } else {
            None
        };
        let mut connection = self.connection();
        let existing = connection.as_ref().map(|existing| existing.service.clone());
        if existing.is_none() {
            *connection = Some(Connection {
                id,
                service: service.clone(),
                death,
            });
            return Ok(service);
        }
        drop(connection);
        if let Some(existing) = existing {
            if let Some(mut recipient) = death.take() {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Ok(existing);
        }
        Err(StatusCode::FAILED_TRANSACTION.into())
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeRollbackManager>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |error| {
            error.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut connection = self.connection();
            let stale = if connection
                .as_ref()
                .map_or(false, |item| item.service == service)
            {
                connection.take()
            } else {
                None
            };
            drop(connection);
            drop(stale);
        }
        result
    }

    pub fn available_rollbacks(&self) -> binder::Result<Vec<NativeRollbackInfo>> {
        self.call(|service| service.r#getAvailableRollbacks())
    }

    pub fn recently_committed_rollbacks(&self) -> binder::Result<Vec<NativeRollbackInfo>> {
        self.call(|service| service.r#getRecentlyCommittedRollbacks())
    }

    pub fn commit_rollback(
        &self,
        rollback_id: i32,
        causes: &[NativeVersionedPackage],
        caller_package: &str,
        callback: &Strong<dyn INativeRollbackStatusCallback>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#commitRollback(rollback_id, causes, caller_package, callback))
    }

    pub fn snapshot_and_restore_user_data(
        &self,
        package_name: &str,
        user_ids: &[i32],
        app_id: i32,
        ce_data_inode: i64,
        se_info: &str,
        token: i32,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#snapshotAndRestoreUserData(
                package_name,
                user_ids,
                app_id,
                ce_data_inode,
                se_info,
                token,
            )
        })
    }

    pub fn notify_staged_session(&self, session_id: i32) -> binder::Result<i32> {
        self.call(|service| service.r#notifyStagedSession(session_id))
    }

    pub fn reload_persisted_data(&self) -> binder::Result<()> {
        self.call(|service| service.r#reloadPersistedData())
    }

    pub fn expire_rollback_for_package(&self, package_name: &str) -> binder::Result<()> {
        self.call(|service| service.r#expireRollbackForPackage(package_name))
    }

    pub fn block_rollback_manager(&self, millis: i64) -> binder::Result<()> {
        self.call(|service| service.r#blockRollbackManager(millis))
    }
}
