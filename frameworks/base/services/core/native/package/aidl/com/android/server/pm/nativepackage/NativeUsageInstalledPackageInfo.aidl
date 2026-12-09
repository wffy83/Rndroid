// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** PackageInfo fields read by UsageStatsService on MSG_UNLOCKED_USER. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeUsageInstalledPackageInfo {
    String packageName;
    long firstInstallTimeMillis;
}
