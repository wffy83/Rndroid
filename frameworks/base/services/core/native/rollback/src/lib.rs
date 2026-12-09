// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RollbackManager owner: authority, persistence, Binder, and Framework client.

#![allow(missing_docs)]

mod binder_service;
mod client;
mod health;
mod health_diagnostics;
mod persistence;
mod runtime;
mod state;
mod system_server;

pub use client::NativeRollbackManagerClient;
pub use health::{
    FAILURE_REASON_NATIVE_CRASH, USER_IMPACT_LEVEL_0, USER_IMPACT_LEVEL_30, USER_IMPACT_LEVEL_60,
    USER_IMPACT_LEVEL_70,
};
pub use runtime::{
    HealthEvent, PreparedRollbackCommit, RollbackAppDataEffects, RollbackClockConfig,
    RollbackDiagnostics, RollbackEffects, RollbackEnvironment, RollbackHealthDiagnosticsEffects,
    RollbackHealthEffects, RollbackHealthEnvironment, RollbackPackageInstallerEffects,
    RollbackPackageState, RollbackScheduler, RollbackSecurityEffects,
    RollbackStorageCredentialState, StorageCredentialProjection, DEFAULT_ROLLBACK_LIFETIME_MILLIS,
    HANDLER_THREAD_TIMEOUT_MILLIS,
};
pub use state::{
    CommitPackage, CommitPlan, DataOperation, InstallSession, InstalledPackage,
    PackageRollbackRecord, RestoreInfo, RollbackRecord, RollbackState, VersionedPackage,
    DATA_POLICY_RESTORE, DATA_POLICY_RETAIN, DATA_POLICY_WIPE, STORAGE_CE, STORAGE_DE,
};
pub use system_server::{
    NativeRollbackHealthAdapter, NativeRollbackOwner, NativeRollbackPackageAdapter,
    NativeRollbackPackageInstallerAdapter, NativeRollbackSystemServerComposition,
    NativeRollbackSystemServerDependencies, NativeRollbackTimeConfigAdapter,
    NativeRollbackUnpublishedBinders, NativeRollbackUserAdapter, RollbackThreadWatchdog,
};

/// Owner-specific Native service endpoint published by the Native system_server host.
pub const ROLLBACK_SERVICE_NAME: &str = "rollback";
