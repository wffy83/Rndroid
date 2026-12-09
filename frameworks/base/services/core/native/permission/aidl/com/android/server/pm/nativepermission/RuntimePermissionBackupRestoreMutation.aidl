// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide One parsed/staged BackupHelper permission record, not an AppOps mutation. */
parcelable RuntimePermissionBackupRestoreMutation {
    String permissionName;
    String groupName;
    boolean background;
    boolean expectedGranted;
    int expectedFlags;
    boolean granted;
    boolean userSet;
    boolean userFixed;
    boolean wasReviewed;
}
