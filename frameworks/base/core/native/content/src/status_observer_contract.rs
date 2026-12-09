// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless ISyncStatusObserver callback contract shared by ContentService's
//! registration entry and SyncStorageEngine's original observer authority.
//! Neither callback registrations nor status state live in this module.

use std::sync::Arc;

/// Original registration/death callback failure, without converting it to a
/// successful no-op at the ContentService boundary.
pub type StatusObserverError = Box<dyn std::error::Error + Send + Sync>;

/// Lifetime token for one Binder death recipient. Dropping it unlinks death.
pub trait SyncStatusDeathRegistration: Send + Sync {}

/// ISyncStatusObserver identity and callbacks transported between ContentService
/// and SyncStorageEngine without moving the observer authority out of Storage.
pub trait SyncStatusObserver: Send + Sync {
    /// Stable Binder object identity used for RemoteCallbackList replacement/removal.
    fn identity(&self) -> u64;
    /// Original remote onStatusChanged transaction; checked remote death is caught
    /// by SyncStorageEngine after it has released its authority monitor.
    fn on_status_changed(&self, which: i32) -> Result<(), binder::Status>;
    /// Installs one death callback for the exact registered Binder identity.
    fn link_death(&self, remove: Arc<dyn Fn() + Send + Sync>)
        -> Result<Box<dyn SyncStatusDeathRegistration>, StatusObserverError>;
}
