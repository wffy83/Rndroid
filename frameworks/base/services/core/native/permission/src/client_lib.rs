// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Narrow in-process contracts consumed by the Package owner on behalf of Permission.
//!
//! These types carry owner-specific immutable facts and completions. They are not a general
//! Framework umbrella and are allowed to change with the two owners during development.

#[cfg(not(native_services_image))]
extern crate self as native_permission_client;
#[cfg(not(native_services_image))]
extern crate native_permission_state;

use native_permission_persistence::RuntimePermissionsDocument;
use std::collections::BTreeSet;
use std::fmt;

/// PermissionManagerInternal queries made by Package metadata and permission checks.
/// The implementation reads the existing Permission owner; Package must not hold its snapshot
/// lock across these calls, since the granted query resolves Package state again.
pub trait PackageInfoPermissionSource: Send + Sync {
    /// PackageManagerInternalBase's original PermissionManagerServiceInternal query. This is
    /// evaluated at ActivityStarter's post-interception slot, not copied into Package state.
    fn is_permissions_review_required(&self, package_name: &str, user_id: u32)
        -> Result<bool, String>;
    /// Original Computer.checkUidPermission delegation; no copied grant state.
    fn check_uid_permission(&self, uid: i32, permission_name: &str) -> binder::Result<i32>;
    /// Package permission check through the same manager, including its shell delegate.
    /// Preserve Binder status so callers can distinguish RemoteException from other failures.
    fn check_package_permission(
        &self,
        package_name: Option<&str>,
        permission_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32>;
    /// Permission names currently owned by this package in the Permission registry.
    fn installed_permissions(&self, package_name: &str) -> Result<BTreeSet<String>, String>;
    /// Granted UID permissions, including the original instant-app filtering and diagnostics.
    fn granted_permissions(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<BTreeSet<String>, String>;
}

/// PackageInfo/ApplicationInfo facts consumed by DefaultPermissionGrantPolicy's system-package
/// classification. Package owns these facts; Permission owns the classification and grant policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefaultPermissionPackageFacts {
    /// Package's appId, independent of the eventual grant target user.
    pub app_id: u32,
    /// Reconciled manifest target SDK.
    pub target_sdk_version: i32,
    /// PackageInfo requested permissions in manifest order, before policy intersections.
    pub requested_permissions: Vec<String>,
    /// ApplicationInfo FLAG_UPDATED_SYSTEM_APP from the active Package setting.
    pub updated_system_app: bool,
    /// ApplicationInfo system-image flag.
    pub system: bool,
    /// ApplicationInfo privileged flag.
    pub privileged: bool,
    /// Active ApplicationInfo persistent flag after scan-time feature handling.
    pub persistent: bool,
    /// ScanPackageUtils' exact current-signature match with the platform package.
    pub platform_signed: bool,
}

/// Rejection returned when Permission persistence can no longer accept a completion or event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistenceScheduleError {
    /// `quit` or `quitSafely` has begun; queues reject new work afterwards.
    QueueClosed,
    /// The libutils Looper worker ended before the event could wake it.
    WorkerUnavailable,
}

impl fmt::Display for PersistenceScheduleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("permission persistence queue has quit"),
            Self::WorkerUnavailable => {
                formatter.write_str("permission persistence worker is unavailable")
            }
        }
    }
}

impl std::error::Error for PersistenceScheduleError {}

/// Permission-owned completion embedded in a PackageManagerBg snapshot request.
pub trait RuntimePermissionSnapshotCompletion: Send + 'static {
    /// Returns the immutable Package/Permission document to `android.bg`.
    fn submit(
        self: Box<Self>,
        document: RuntimePermissionsDocument,
    ) -> Result<(), PersistenceScheduleError>;
}

/// One owner-specific completion posted from `android.bg` to PackageManagerBg.
pub struct RuntimePermissionSnapshotRequest {
    user_id: u32,
    completion: Option<Box<dyn RuntimePermissionSnapshotCompletion>>,
}

impl RuntimePermissionSnapshotRequest {
    /// Creates a request around a Permission-owned single-use completion.
    pub fn new(user_id: u32, completion: Box<dyn RuntimePermissionSnapshotCompletion>) -> Self {
        Self {
            user_id,
            completion: Some(completion),
        }
    }

    /// Android user whose immutable Package/Permission snapshot is required.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Posts the completed immutable document back to the Permission `android.bg` queue.
    pub fn submit(
        mut self,
        document: RuntimePermissionsDocument,
    ) -> Result<(), PersistenceScheduleError> {
        self.completion
            .take()
            .ok_or(PersistenceScheduleError::WorkerUnavailable)?
            .submit(document)
    }
}

/// Package owner boundary invoked when the Permission debounce expires.
pub trait RuntimePermissionSnapshotSink: Send + Sync + 'static {
    /// Enqueues a current Package/Permission snapshot request for one user.
    fn request_runtime_permission_snapshot(
        &self,
        request: RuntimePermissionSnapshotRequest,
    ) -> Result<(), String>;
}

impl<F> RuntimePermissionSnapshotSink for F
where
    F: Fn(RuntimePermissionSnapshotRequest) -> Result<(), String> + Send + Sync + 'static,
{
    fn request_runtime_permission_snapshot(
        &self,
        request: RuntimePermissionSnapshotRequest,
    ) -> Result<(), String> {
        self(request)
    }
}

/// Package-owner facts needed by one-time Permission sessions.
pub trait OneTimePackageUidSource: Send + Sync + 'static {
    /// Resolves an installed package to its full per-user Android UID.
    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String>;
}

/// Package-owned facts revalidated by Permission before a RoleController permission mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolePermissionPackageSnapshot {
    app_id: u32,
    target_sdk_version: i32,
    instant_app: bool,
    requested_permissions: BTreeSet<String>,
}

impl RolePermissionPackageSnapshot {
    /// Creates one immutable Package-to-Permission snapshot.
    pub fn new(
        app_id: u32,
        target_sdk_version: i32,
        instant_app: bool,
        requested_permissions: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            app_id,
            target_sdk_version,
            instant_app,
            requested_permissions: requested_permissions.into_iter().collect(),
        }
    }

    /// Package appId without a user component.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Installed application's target SDK.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }

    /// Whether this user has the package installed as an instant application.
    pub fn is_instant_app(&self) -> bool {
        self.instant_app
    }

    /// Whether this exact package requests a permission after manifest reconciliation.
    pub fn requests_permission(&self, permission_name: &str) -> bool {
        self.requested_permissions.contains(permission_name)
    }
}

/// Narrow in-process Package authority consumed by Permission's controller-only Binder facade.
pub trait RolePermissionPackageSource: Send + Sync + 'static {
    /// Returns current installed Package facts, or `None` for an absent package/user pair.
    fn role_permission_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePermissionPackageSnapshot>, String>;
}
