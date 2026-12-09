// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeExtraValue;
import com.android.server.pm.nativeshortcut.NativeShortcutInfo;

/** @hide One ordered Package/Shortcut event sent to LauncherApps callbacks. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativePackageEvent {
    int kind;
    int userId;
    @nullable String packageName;
    String[] packageNames;
    boolean replacing;
    float loadingProgress;
    int[] visibilityAllowListAppIds;
    NativeExtraValue[] launcherExtras;
    NativeShortcutInfo[] shortcuts;
}
