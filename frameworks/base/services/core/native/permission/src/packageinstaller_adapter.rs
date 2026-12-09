// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission-owned live authorization adapter for PackageInstaller.
//!
//! PackageInstaller captures Binder caller UID/PID at its boundary and supplies those exact
//! values here.  This adapter retains only projections from one
//! [`NativePermissionSystemServerComposition`]; it neither captures nor clears Binder identity,
//! caches a grant, nor combines Permission with Package, User, AppOps, or installer policy.

use crate::native_package_installer::PackageInstallerPermissionEnvironmentSource;
use crate::native_permission_manager::system_server::{
    NativePermissionSystemServerComposition, PermissionCrossProfileAppsProjection,
    PermissionDomainVerificationProjection, PermissionSettingsProviderProjection,
};

/// PackageInstaller's live view of the one Permission authority.
///
/// Every operation first verifies the same restore, AMS attachment, AppOps reverse-binding,
/// public-Binder publication, and stable `systemReady` state used by Permission's existing
/// process-local consumers.  The PID-aware route then enters AMS's component-permission
/// authority, while the explicitly UID-only route enters Permission's current UID grant source.
#[derive(Clone)]
pub struct NativePackageInstallerPermissionEnvironment {
    permissions: PermissionSettingsProviderProjection,
    uid_permissions: PermissionDomainVerificationProjection,
    publication: PermissionCrossProfileAppsProjection,
}

impl NativePackageInstallerPermissionEnvironment {
    /// Creates the adapter from exactly one Permission system-server composition.
    ///
    /// The retained projections stay live for the composition lifetime.  They do not snapshot
    /// permissions, publication state, or Binder identity.
    pub fn new(permission: &NativePermissionSystemServerComposition) -> Self {
        Self {
            permissions: permission.settings_provider_permission_projection(),
            uid_permissions: permission.domain_verification_permission_projection(),
            publication: permission.cross_profile_apps_permission_projection(),
        }
    }

    fn ensure_permission_ready(&self) -> Result<(), String> {
        // This is only Permission's shared lifecycle/currentness proof.  It does not make a
        // CrossProfileApps decision or issue a permission_checker transaction.
        self.publication
            .ensure_cross_profile_apps_permission_ready()
            .map_err(|error| format!("PackageInstaller Permission authority is not ready: {error}"))
    }
}

impl PackageInstallerPermissionEnvironmentSource for NativePackageInstallerPermissionEnvironment {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_permission_ready()
    }

    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.ensure_permission_ready()?;
        let uid = u32::try_from(uid)
            .map_err(|_| format!("PackageInstaller supplied negative Android UID {uid}"))?;
        // `pid` is the original Binder PID captured by PackageInstaller, including when its
        // caller has cleared identity before this authorization check.  Forward it unchanged.
        self.permissions.check_permission(permission, pid, uid)
    }

    fn has_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String> {
        self.ensure_permission_ready()?;
        // This route is intentionally reserved for PackageInstaller's AOSP UID-only checks;
        // it does not synthesize a PID or reinterpret a caller as a package.
        self.uid_permissions.check_uid_permission(uid, permission)
    }
}
