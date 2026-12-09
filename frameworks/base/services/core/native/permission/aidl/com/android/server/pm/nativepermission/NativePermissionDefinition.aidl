// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** Native Framework projection of one reconciled permission definition. @hide */
parcelable NativePermissionDefinition {
    String name;
    String declaringPackage;
    int permissionType;
    int protectionLevel;
    int flags;
    @nullable String groupName;
    @nullable String backgroundPermission;
    @nullable String nonLocalizedLabel;
    @nullable String nonLocalizedDescription;
    int declaringAppId;
}
