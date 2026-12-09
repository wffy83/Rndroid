// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeAppOpEntry;

/** @hide Native value projection of Android 14 AppOpsManager.PackageOps. */
parcelable NativePackageAppOps {
    @nullable String packageName;
    int uid;
    NativeAppOpEntry[] operations;
}
