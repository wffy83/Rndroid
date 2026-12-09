// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** Ordered ResolveInfo.activityInfo.applicationInfo projection used by resource APK lookup. */
parcelable NativeResourceActivity {
    String packageName;
    String sourceDir;
}
