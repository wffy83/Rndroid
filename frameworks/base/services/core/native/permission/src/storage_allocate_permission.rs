// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission-owned authorization for StorageManager's aggressive allocation flag.
//!
//! API 34 performs this check inside `StorageManagerService.adjustAllocateFlags`, before it
//! clears Binder identity for the AppOps query. This handle captures the identity at that exact
//! call, then enters Permission's existing live `Context.checkPermission` projection. It owns no
//! grant state, caller cache, Storage flags, AppOps policy, thread, or Binder service.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use native_binder_process::BinderTransactionContext;
use native_permission_manager::system_server::{
    NativePermissionSystemServerComposition, PermissionSettingsProviderProjection,
};

const ALLOCATE_AGGRESSIVE_PERMISSION: &str = "android.permission.ALLOCATE_AGGRESSIVE";
const STORAGE_MANAGER_SERVICE_TAG: &str = "StorageManagerService";

/// Live Permission handle consumed only by StorageManager's allocate-flag adjustment.
#[derive(Clone)]
pub struct NativeStorageAllocateAggressivePermissionAuthority {
    permissions: PermissionSettingsProviderProjection,
}

impl NativeStorageAllocateAggressivePermissionAuthority {
    /// Obtains a live handle from the one restored Permission system-server composition.
    pub fn new(permission: &NativePermissionSystemServerComposition) -> Self {
        Self {
            permissions: permission.settings_provider_permission_projection(),
        }
    }

    /// Mirrors API-34 `enforceCallingOrSelfPermission(ALLOCATE_AGGRESSIVE, TAG)`.
    ///
    /// The UID and PID are captured before any readiness or owner call. The AOSP check has no
    /// attribution-tag argument; `BinderTransactionContext` preserves the existing transaction
    /// work-source scope and neither clears nor substitutes identity.
    pub fn enforce_for_current_call(&self) -> Result<(), String> {
        let transaction = BinderTransactionContext::capture();
        let granted = self.permissions.check_permission(
            ALLOCATE_AGGRESSIVE_PERMISSION,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )?;
        if granted {
            Ok(())
        } else {
            Err(format!(
                "{STORAGE_MANAGER_SERVICE_TAG}: Neither user {} nor current process has {ALLOCATE_AGGRESSIVE_PERMISSION}.",
                transaction.calling_uid()
            ))
        }
    }
}
