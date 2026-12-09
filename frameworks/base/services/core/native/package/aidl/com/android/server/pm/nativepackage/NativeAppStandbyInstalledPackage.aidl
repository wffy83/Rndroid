// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** One ordered PackageInfo row from AppStandby's system-user defaults query. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeAppStandbyInstalledPackage {
    String packageName;
    boolean isSystemApp;
}
