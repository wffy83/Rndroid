// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** One ordered ApplicationInfo row from AppStandby's phase-500 system query. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeAppStandbyInstalledApplication {
    String packageName;
    int uid;
}
