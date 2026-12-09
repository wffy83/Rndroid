// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission-owned adapter for RecoverySystem's API-34 `RECOVERY` enforcement.
//!
//! RecoverySystemService enforces the permission synchronously inside its request lock, before
//! setup-BCB. This adapter captures the current Binder UID/PID at that exact call and forwards it
//! to Permission's existing live `Context.checkPermission` projection. It owns no grant state,
//! caller cache, thread, or Recovery policy and never clears or substitutes Binder identity.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use native_binder_process::BinderTransactionContext;
use native_permission_manager::system_server::{
    NativePermissionSystemServerComposition, PermissionCrossProfileAppsProjection,
    PermissionSettingsProviderProjection,
};
use native_recovery_system::RecoveryPermissionAuthority;

const RECOVERY_PERMISSION: &str = "android.permission.RECOVERY";

/// Live Permission adapter injected into the process-local RecoverySystem authority.
///
/// Both retained projections are created from one Permission composition. The publication gate
/// therefore cannot be paired with a UID permission source from another boot instance.
#[derive(Clone)]
pub struct NativeRecoveryPermissionAuthority {
    permissions: PermissionSettingsProviderProjection,
    publication: PermissionCrossProfileAppsProjection,
}

impl NativeRecoveryPermissionAuthority {
    /// Creates the adapter from exactly one restored Permission composition.
    pub fn new(permission: &NativePermissionSystemServerComposition) -> Self {
        Self {
            permissions: permission.settings_provider_permission_projection(),
            publication: permission.cross_profile_apps_permission_projection(),
        }
    }

    fn ensure_permission_ready(&self) -> Result<(), String> {
        // The shared CrossProfileApps gate is Permission's existing read-only proof that Package
        // restore, AMS UID-source attachment, AppOps reverse binding, all public Permission
        // Binders, and any in-flight/failed systemReady transition are current. No
        // CrossProfileApps decision or permission_checker transaction is performed here.
        self.publication
            .ensure_cross_profile_apps_permission_ready()
            .map_err(|error| format!("Recovery Permission authority is not ready: {error}"))
    }
}

impl RecoveryPermissionAuthority for NativeRecoveryPermissionAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_permission_ready()
    }

    fn enforce_recovery_permission(&self) -> Result<(), String> {
        // Capture before any readiness work: Context.enforceCallingOrSelfPermission observes the
        // identity at this call site, including the local-process identity when no Binder
        // transaction is active. BinderTransactionContext does not clear or replace it.
        let transaction = BinderTransactionContext::capture();
        self.ensure_permission_ready()?;
        let granted = self.permissions.check_permission(
            RECOVERY_PERMISSION,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )?;
        if granted {
            Ok(())
        } else {
            Err(format!(
                "Binder caller pid {} uid {} lacks {RECOVERY_PERMISSION}",
                transaction.calling_pid(),
                transaction.calling_uid()
            ))
        }
    }
}
