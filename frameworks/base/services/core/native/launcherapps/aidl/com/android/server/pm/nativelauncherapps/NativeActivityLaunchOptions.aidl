// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide LauncherApps' API-34 subset of ActivityOptions consumed by D03/D04. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeActivityLaunchOptions {
    boolean applyActivityFlagsForBubbles;
    boolean applyMultipleTaskFlagForShortcut;
    boolean applyNoUserActionFlagForShortcut;
    int pendingIntentBackgroundActivityStartMode;
    @nullable String splashScreenTheme;
}
