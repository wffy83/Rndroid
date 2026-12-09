// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/**
 * @hide Exact AppOps-owned raw-mode fact supplied by PermissionController while it joins the
 * Permission and AppOps snapshots. Permission stores none of these values.
 */
parcelable RuntimePermissionBackupAppOpState {
    String permissionName;
    String opName;
    int rawMode;
    boolean appOpAllowed;
}
