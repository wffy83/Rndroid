// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/**
 * @hide AppOps-owned runtime-permission backup fact for one mapped permission.
 *
 * rawMode is resolved through the API-34 switch and UID, package, default precedence. appOpAllowed
 * is the exact AppPermissionGroup backup predicate: rawMode is MODE_ALLOWED or MODE_FOREGROUND.
 */
parcelable RuntimePermissionBackupAppOpState {
    String permissionName;
    String opName;
    int rawMode;
    boolean appOpAllowed;
}
