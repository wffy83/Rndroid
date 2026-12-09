// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.RuntimePermissionBackupPackage;

/** @hide One generation-coherent installed-package batch for runtime-permission backup. */
parcelable RuntimePermissionBackupSnapshot {
    long packageGeneration;
    int userId;
    RuntimePermissionBackupPackage[] packages;
}
