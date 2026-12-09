// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide One ordered SystemConfig split-permission rule consumed by RoleController. */
parcelable RoleSplitPermission {
    String splitPermission;
    String[] newPermissions;
    int targetSdk;
}
