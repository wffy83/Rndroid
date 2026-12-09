// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.RuntimePermissionBackupSigningDigest;

/** @hide Package-owned live PackageInfo facts consumed by runtime-permission backup/restore. */
parcelable RuntimePermissionBackupPackage {
    String packageName;
    int uid;
    int targetSdkVersion;
    boolean system;
    String[] requestedPermissions;
    RuntimePermissionBackupSigningDigest[] currentCertificateDigests;
    RuntimePermissionBackupSigningDigest[] pastCertificateDigests;
}
