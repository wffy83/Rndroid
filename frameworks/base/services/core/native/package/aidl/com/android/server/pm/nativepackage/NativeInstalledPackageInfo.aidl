// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** Ordered PackageInfo projection; permission decisions remain with the real consumer. */
parcelable NativeInstalledPackageInfo {
    String packageName;
    @nullable String[] requestedPermissions;
    @nullable int[] requestedPermissionsFlags;
    boolean hasApplicationInfo;
    int applicationUid;
    /** Exact ApplicationInfo.FLAG_INSTALLED projection, not PackageInfo availability. */
    boolean applicationInstalled;
    int applicationTargetSdkVersion;
    boolean applicationIsVendor;
    boolean applicationIsOem;
    boolean applicationIsProduct;
}
