// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentService's original mSyncManagerLock/mSyncManager and lifecycle entry points.
//! Construction remains in SyncManager; only a successfully returned constructor assigns the
//! ContentService field. A failed constructor is never cached as either success or failure.

use super::production_adapter::{ContentLocalSyncRequest, ContentSyncEffectsSource};
use native_framework::native_content_runtime::ContentError;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};
use native_framework::native_account_framework_values::Account;
use native_framework::native_bundle::Bundle;
use native_framework::native_content_runtime::sync_types::SyncRequest as FrameworkSyncRequest;

/// Original nullable EndPoint specification for requests/cancellation, not Storage authority.
#[derive(Clone)]
pub struct ContentSyncTarget {
    pub account: Option<Account>, pub authority: Option<String>, pub user: i32,
}
/// Original scheduleSync inputs captured before ContentService clears Binder identity.
pub struct ContentSyncRequest {
    pub target: ContentSyncTarget, pub extras: Option<Bundle>, pub reason: i32,
    pub target_sync_state: i32, pub exemption: i32, pub calling_uid: i32,
    pub calling_pid: i32, pub calling_package: Option<String>,
}

pub trait ContentSyncManager: Send + Sync {
    fn schedule_sync(&self, request: ContentSyncRequest) -> Result<(), ContentError>;
    fn clear_scheduled_sync_operations(&self, target: ContentSyncTarget) -> Result<(), ContentError>;
    fn cancel_scheduled_sync_operation(&self, target: ContentSyncTarget, extras: Bundle)
        -> Result<(), ContentError>;
    fn cancel_active_sync(&self, target: ContentSyncTarget, extras: Option<Bundle>, why: &str)
        -> Result<(), ContentError>;
    fn update_or_add_periodic_sync(&self, target: ContentSyncTarget, period_seconds: i64,
        flex_seconds: i64, extras: Option<Bundle>) -> Result<(), ContentError>;
    fn remove_periodic_sync(&self, target: ContentSyncTarget, extras: Option<Bundle>, why: &str)
        -> Result<(), ContentError>;
    fn periodic_syncs(&self, target: ContentSyncTarget) -> Result<Vec<FrameworkSyncRequest>, ContentError>;
    fn sync_adapter_packages_for_authority(&self, authority: &str, calling_uid: u32, user: i32)
        -> Result<Vec<String>, ContentError>;
    fn get_sync_automatically(&self, target: ContentSyncTarget) -> Result<bool, ContentError>;
    fn set_sync_automatically(&self, target: ContentSyncTarget, enabled: bool, exemption: i32,
        calling_uid: i32, calling_pid: i32) -> Result<(), ContentError>;
    fn get_is_syncable(&self, target: ContentSyncTarget) -> Result<i32, ContentError>;
    fn set_is_syncable(&self, target: ContentSyncTarget, syncable: i32,
        calling_uid: i32, calling_pid: i32) -> Result<(), ContentError>;
    fn sync_adapter_package_as_user(&self, _account_type: &str, _authority: &str,
        _calling_uid: u32, _user: i32) -> Result<Option<String>, ContentError> {
        Err(ContentError::Operation(
            "SyncManager adapter package query owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, _mask: i32, _uid: u32,
        _observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, _identity: u64) -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError>;
    fn on_start_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError>;
    fn schedule_local_sync(&self, request: ContentLocalSyncRequest) -> Result<(), ContentError>;
}

/// Required constructor edge. Implementations must execute the original complete SyncManager
/// constructor and retain its independently assigned sInstance/partial fields on failure.
/// There is deliberately no absent-owner, empty-success or phase-600 fallback implementation.
pub trait ContentSyncManagerConstructor: Send + Sync {
    fn construct(&self) -> Result<Arc<dyn ContentSyncManager>, ContentError>;
}

pub struct ContentSyncManagerLifecycle {
    monitor: Monitor,
    manager: Mutex<Option<Arc<dyn ContentSyncManager>>>,
    constructor: Arc<dyn ContentSyncManagerConstructor>,
}

impl ContentSyncManagerLifecycle {
    pub fn new(constructor: Arc<dyn ContentSyncManagerConstructor>) -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            manager: Mutex::new(None),
            constructor,
        })
    }

    fn current(&self) -> Option<Arc<dyn ContentSyncManager>> {
        self.manager
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn get_sync_manager(&self) -> Result<Arc<dyn ContentSyncManager>, ContentError> {
        let _guard = self.monitor.enter();
        if let Some(manager) = self.current() {
            return Ok(manager);
        }
        // Keep the Android reentrant monitor across the original constructor call, but do not
        // hold a Rust data lock across registration, Binder calls or callbacks.
        let manager = self.constructor.construct()?;
        *self
            .manager
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(manager.clone());
        Ok(manager)
    }

    pub fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        if phase == 550 {
            self.get_sync_manager()?;
        }
        // A prior onBootPhase failure cannot make a later phase lazily construct the manager.
        // Likewise, a manager constructed by an earlier API call receives every later phase.
        if let Some(manager) = self.current() {
            manager.on_boot_phase(phase)?;
        }
        Ok(())
    }

    pub fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        if let Some(manager) = self.current() {
            manager.on_start_user(user)?;
        }
        Ok(())
    }

    pub fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        if let Some(manager) = self.current() {
            manager.on_unlock_user(user)?;
        }
        Ok(())
    }

    pub fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        if let Some(manager) = self.current() {
            manager.on_stop_user(user)?;
        }
        Ok(())
    }
}

impl ContentSyncEffectsSource for ContentSyncManagerLifecycle {
    fn sync_api_manager(&self) -> Result<Arc<dyn ContentSyncManager>, ContentError> {
        self.get_sync_manager()
    }
    fn sync_adapter_package_as_user(&self, account_type: &str, authority: &str,
        calling_uid: u32, user: i32) -> Result<Option<String>, ContentError> {
        self.get_sync_manager()?.sync_adapter_package_as_user(
            account_type, authority, calling_uid, user)
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, mask: i32, uid: u32,
        observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        self.get_sync_manager()?.add_status_change_listener(mask, uid, observer)
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, identity: u64) -> Result<(), ContentError> {
        self.get_sync_manager()?.remove_status_change_listener(identity)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        ContentSyncManagerLifecycle::on_boot_phase(self, phase)
    }
    fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        ContentSyncManagerLifecycle::on_start_user(self, user)
    }
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        ContentSyncManagerLifecycle::on_unlock_user(self, user)
    }
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        ContentSyncManagerLifecycle::on_stop_user(self, user)
    }
    fn acquire_sync_manager(&self) -> Result<(), ContentError> {
        self.get_sync_manager().map(|_| ())
    }

    fn schedule_local_sync(&self, request: ContentLocalSyncRequest) -> Result<(), ContentError> {
        self.get_sync_manager()
            .and_then(|manager| manager.schedule_local_sync(request))
    }
}
