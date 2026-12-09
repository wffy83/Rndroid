// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeActivityInfo;
import com.android.server.pm.nativelauncherapps.NativeActivityOverride;
import com.android.server.pm.nativelauncherapps.NativeApplicationInfo;
import com.android.server.pm.nativelauncherapps.NativeLauncherExtras;
import com.android.server.pm.nativelauncherapps.NativeSessionInfo;
import com.android.server.pm.nativelauncherapps.NativeShortcutInfo;
import com.android.server.pm.nativelauncherapps.NativeUsageLimit;

/** @hide Typed result for one LauncherApps read/action; no generic Bundle transport exists. */
@RustDerive(Clone=true)
parcelable NativeLauncherResult {
    boolean booleanValue;
    int intValue;
    /** `queryActivitiesForUser` returned null because profile access was denied. */
    boolean profileAccessDenied;
    @nullable NativeActivityInfo resolvedActivity;
    @nullable NativeApplicationInfo application;
    @nullable NativeLauncherExtras launcherExtras;
    NativeActivityInfo[] activities;
    NativeActivityOverride[] activityOverrides;
    NativeShortcutInfo[] shortcuts;
    NativeSessionInfo[] sessions;
    @nullable NativeUsageLimit usageLimit;
}
