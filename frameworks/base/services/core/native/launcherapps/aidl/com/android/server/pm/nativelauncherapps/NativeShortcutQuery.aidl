// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeComponent;

/** @hide Exact LauncherApps shortcut query constraints. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutQuery {
    long changedSince;
    @nullable String packageName;
    @nullable String[] shortcutIds;
    @nullable String[] locusIds;
    @nullable NativeComponent activity;
    int queryFlags;
}
