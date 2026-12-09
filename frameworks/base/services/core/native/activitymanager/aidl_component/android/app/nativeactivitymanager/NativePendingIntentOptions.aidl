// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

/** @hide PendingIntent-owned projection of ActivityOptions/BroadcastOptions send facts. */
parcelable NativePendingIntentOptions {
    @nullable byte[] activityOptionsBundle;
    boolean hasSplashScreenStyle;
    int splashScreenStyle;
    int pendingIntentLaunchFlags;
    boolean hasBackgroundActivityLaunchAllowed;
    boolean backgroundActivityLaunchAllowed;
    long temporaryAllowlistDurationMillis;
    int temporaryAllowlistType;
    int temporaryAllowlistReasonCode;
    @nullable String temporaryAllowlistReason;
    boolean alarmBroadcast;
    boolean interactiveBroadcast;
}
