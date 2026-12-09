// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeComponent;
import com.android.server.pm.nativelauncherapps.NativeShortcutQuery;

/** @hide Coarse typed LauncherApps read operation. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeLauncherRequest {
    int kind;
    int userId;
    String callingPackage;
    @nullable String packageName;
    @nullable NativeComponent component;
    @nullable String shortcutId;
    @nullable NativeShortcutQuery shortcutQuery;
    int flags;
}
