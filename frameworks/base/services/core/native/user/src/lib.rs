// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 User authority state.
//!
//! This crate owns Android users and profiles.  It deliberately does not model the Java
//! `UserManager` facade.  Binder authorization, SystemServer-main Handler dispatch, Package /
//! Storage / LockSettings effects, and D03 lifecycle delivery are attached by the User service
//! crate; the persistent state and transition plans remain here under the AOSP User owner.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_state;
#[cfg(not(native_services_image))]
extern crate native_pm_resilient_file;
#[cfg(not(native_services_image))]
extern crate native_system_config;

pub mod app_restrictions;
mod defaults;
pub mod persistence;
mod product_config;
pub mod registry;
pub mod system_package_installer;
pub mod types;
pub mod user_data_preparer;

pub use app_restrictions::{
    ApplicationRestrictionValue, ApplicationRestrictions, ApplicationRestrictionsDiagnostic,
    ApplicationRestrictionsStore,
};
pub use persistence::{LoadDiagnostic, UserStore};
pub use product_config::{UserProductConfigLoadError};
#[cfg(not(native_services_image))]
pub use product_config::{UserProductRuntimeFacts};
pub use registry::{
    BootUserCleanup,
    CreateEffect,
    CreatePreflight,
    CreateRequest,
    DeferredUserWrite,
    DevicePolicyRestrictionsTransition,
    PostCreateEffect,
    RemoveEffect,
    RemoveTransition,
    RemoveWhenPossiblePlan,
    RestrictionEffect,
    RestrictionTransition,
    UserMetadataEffect,
    UserMetadataTransition,
    UserRegistry,
    UserRegistryError,
    UserStorageLifecycleEffect,
    UserUnlockedState,
    UserUnlockingOrUnlockedState,
    STORAGE_FLAG_CE,
    STORAGE_FLAG_DE,
};
#[cfg(not(native_services_image))]
pub use registry::{
    CreateTransition,
    DefaultGuestRestrictionsTransition,
    PreparedCreate,
    ReconcileStorageUser,
    RemoveMetadataTransition,
    SeedAccountData,
    UserStorageLifecycleTransition,
};
pub use system_package_installer::{
    ExistingSystemPackageState,
    SystemConfigUserTypePackages,
    SystemPackage,
    SystemPackageInstallChange,
    SystemPackageUser,
    UserSystemPackageInstaller,
};
#[cfg(not(native_services_image))]
pub use system_package_installer::{UserSystemPackageInstallerError};
pub use types::*;
pub use user_data_preparer::{
    ReconcileDirectoryEntry,
    UserDataInstallerBackend,
    UserDataPreparer,
    UserDataPreparerBatchCompletion,
    UserDataPreparerBatchOperation,
    UserDataPreparerBatchStatus,
    UserDataPreparerCompletionEffects,
    UserDataPreparerPackageLock,
    UserDataPreparerPackageLockGuard,
    UserDataPreparerReport,
    UserDataPreparerOperationError,
    UserStorageBackend,
    UserStorageFlagOutcome,
    UserVolumeStorageBatchResult,
};
#[cfg(not(native_services_image))]
pub use user_data_preparer::{UserDataPreparerDiagnostic};
