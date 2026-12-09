// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide Live Permission-owned API-34 BackupHelper fact for one visible runtime permission. */
parcelable RuntimePermissionBackupPermissionState {
    String permissionName;
    String groupName;
    boolean background;
    boolean granted;
    int flags;
}
