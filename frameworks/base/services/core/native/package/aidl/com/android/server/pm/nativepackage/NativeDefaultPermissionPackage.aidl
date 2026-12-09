// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** PackageInfo fields consumed by the default policy; no permission decisions live here. */
parcelable NativeDefaultPermissionPackage {
    String packageName;
    int appId;
    int targetSdkVersion;
    @nullable String[] requestedPermissions;
    boolean updatedSystemApp;
    boolean system;
    boolean privileged;
    boolean persistent;
    boolean platformSigned;
}
