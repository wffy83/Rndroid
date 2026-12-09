// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeActivityLaunchOptions;
import com.android.server.pm.nativelauncherapps.NativeComponent;
import com.android.server.pm.nativelauncherapps.NativeRect;

/** @hide Coarse typed LauncherApps mutation or direct-launch operation. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeLauncherAction {
    int kind;
    int userId;
    String callingPackage;
    @nullable String callingFeatureId;
    @nullable String packageName;
    @nullable NativeComponent component;
    @nullable String shortcutId;
    String[] shortcutIds;
    int cacheFlags;
    @nullable NativeRect sourceBounds;
    @nullable NativeActivityLaunchOptions options;
}
