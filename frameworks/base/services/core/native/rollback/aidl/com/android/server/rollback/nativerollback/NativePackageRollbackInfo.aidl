// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.rollback.nativerollback;

import com.android.server.rollback.nativerollback.NativeVersionedPackage;

parcelable NativePackageRollbackInfo {
    NativeVersionedPackage versionRolledBackFrom;
    NativeVersionedPackage versionRolledBackTo;
    boolean isApex;
    boolean isApkInApex;
    int rollbackDataPolicy;
}
