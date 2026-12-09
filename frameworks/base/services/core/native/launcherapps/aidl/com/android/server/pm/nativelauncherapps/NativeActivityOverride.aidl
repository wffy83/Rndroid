// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeActivityInfo;

/** @hide One source-package key from LauncherApps.getActivityOverrides(). */
@RustDerive(Clone=true)
parcelable NativeActivityOverride {
    String sourcePackageName;
    NativeActivityInfo activity;
}
