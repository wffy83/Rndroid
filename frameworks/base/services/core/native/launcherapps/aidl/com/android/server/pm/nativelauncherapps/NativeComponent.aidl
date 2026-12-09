// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide Typed ComponentName projection owned by the LauncherApps boundary. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeComponent {
    char[] packageName;
    char[] className;
}
