// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettings construction, LocalService and persisted-read Binder. Later readiness is pending.
mod recoverable_database;
mod application_key_storage;
mod cleanup;
mod snapshot_storage;
mod key_store_proxy;
mod platform_key_manager;
mod recoverable_manager;
mod storage;
mod injector;
mod strong_auth;
mod credential_response;
mod password_slot_manager;
mod synthetic_password_manager;
mod synthetic_password_crypto;
mod managed_profile_password_cache;
mod biometric_deferred_queue;
mod reboot_escrow_manager;
mod service;
mod local_service;
mod lifecycle;
mod system_ready;
mod binder_local;
pub use lifecycle::LockSettingsLifecycle;
pub use system_ready::LockSettingsReadyError;
pub use service::LockSettingsService;
pub use synthetic_password_manager::SyntheticPasswordManager;
pub use managed_profile_password_cache::ManagedProfilePasswordCache;
pub use biometric_deferred_queue::BiometricDeferredQueue;
pub use reboot_escrow_manager::{RebootEscrowManager, RebootEscrowCallbacks};
pub use strong_auth::{LockSettingsStrongAuth, SynchronizedStrongAuthTracker, StrongAuthError};
pub use storage::LockSettingsStorage;
pub use injector::{LockSettingsInjector, RebootEscrowConstructionError};
pub use recoverable_database::{DatabaseContext, RecoverableKeyStoreDb};
pub use application_key_storage::{ApplicationKeyError, ApplicationKeyStorage};
pub use platform_key_manager::PlatformKeyManager;
pub use recoverable_manager::{RecoverableKeyStoreManager, RecoverableManagerError};
pub use cleanup::{CleanupError, CleanupManager};
pub use snapshot_storage::{RecoverySnapshotStorage, SnapshotError};
