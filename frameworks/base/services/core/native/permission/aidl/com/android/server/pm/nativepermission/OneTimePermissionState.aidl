// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide Permission-owned definition, group owner, grant, and flags snapshot. */
parcelable OneTimePermissionState {
    String name;
    String declaringPackage;
    @nullable String group;
    @nullable String groupDeclaringPackage;
    @nullable String backgroundPermission;
    int protectionLevel;
    int definitionFlags;
    boolean granted;
    int flags;
}
