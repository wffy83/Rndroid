// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Process-local adapter joining Permission's live context check to Backup's frozen contract.
//!
//! API 34 evaluates `android.permission.BACKUP` synchronously on the original Binder caller PID
//! and UID before `UserBackupManagerService` posts accepted work to its Handler. This adapter owns
//! no identity, grant state, cache, registry, thread, or Backup policy: it forwards every call to
//! the one restored Permission/Package authority through AMS's component-permission path.

use native_backup::BackupDataChangedPermissionSource;
use native_permission_manager::system_server::PermissionSettingsProviderProjection;

const BACKUP_PERMISSION: &str = "android.permission.BACKUP";

/// Live Permission-owned raw grant source for `UserBackupManagerService.dataChangedTargets`.
///
/// The retained projection rechecks Permission restore and AMS attachment readiness on every
/// call. It then applies the current PID-denied, root/system, isolated-UID, and UID-grant rules
/// against the original caller values supplied at Backup's Binder boundary.
#[derive(Clone)]
pub struct NativeBackupDataChangedPermissionSource {
    permissions: PermissionSettingsProviderProjection,
}

impl NativeBackupDataChangedPermissionSource {
    /// Joins Backup to Permission's existing live `Context.checkPermission` projection.
    pub fn new(permissions: PermissionSettingsProviderProjection) -> Self {
        Self { permissions }
    }
}

impl BackupDataChangedPermissionSource for NativeBackupDataChangedPermissionSource {
    fn has_backup_permission(&self, pid: i32, uid: u32) -> Result<bool, String> {
        self.permissions
            .check_permission(BACKUP_PERMISSION, pid, uid)
    }
}
