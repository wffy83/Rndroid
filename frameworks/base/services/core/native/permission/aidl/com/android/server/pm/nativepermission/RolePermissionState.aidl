// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide Permission-owner facts consumed by Android 14 RoleController. */
parcelable RolePermissionState {
    String name;
    @nullable String backgroundPermission;
    int protectionLevel;
    int definitionFlags;
    boolean granted;
    int flags;
}
