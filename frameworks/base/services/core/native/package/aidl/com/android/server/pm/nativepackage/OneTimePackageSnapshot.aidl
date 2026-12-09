// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Package-owned facts for one PermissionController timeout. */
parcelable OneTimePackageSnapshot {
    String packageName;
    int uid;
    int targetSdkVersion;
    String[] requestedPermissions;
}
