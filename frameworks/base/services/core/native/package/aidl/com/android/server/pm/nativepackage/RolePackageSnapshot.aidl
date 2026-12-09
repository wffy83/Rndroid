// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Package/ApplicationInfo facts consumed by the Native RoleController. */
parcelable RolePackageSnapshot {
    String packageName;
    int uid;
    int targetSdkVersion;
    String[] requestedPermissions;
    boolean hasFactoryPackage;
    String[] factoryRequestedPermissions;
    boolean system;
    boolean updatedSystemApp;
    boolean enabled;
    boolean instantApp;
    boolean declaresNonDynamicSharedLibrary;
}
