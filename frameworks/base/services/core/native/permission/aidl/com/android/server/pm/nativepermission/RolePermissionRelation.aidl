// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide One installed foreground permission and its existent background extension. */
parcelable RolePermissionRelation {
    String foregroundPermission;
    String backgroundPermission;
}
