// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

/** @hide Owner-specific value form of android.content.ComponentName. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCrossProfileComponent {
    String packageName;
    String className;
}
