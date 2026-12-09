// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide Native value form of ComponentName. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeComponent {
    String packageName;
    String className;
}
