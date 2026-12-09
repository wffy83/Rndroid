// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.RuntimePermissionBackupPackage;

/** @hide Fresh Package result for one initial or delayed runtime-permission restore. */
parcelable RuntimePermissionBackupRequery {
    long packageGeneration;
    int userId;
    @nullable RuntimePermissionBackupPackage packageInfo;
}
