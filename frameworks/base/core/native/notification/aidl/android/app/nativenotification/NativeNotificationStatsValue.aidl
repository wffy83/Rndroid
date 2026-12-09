// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** Original NotificationStats state at an onNotificationRemoved callback. */
parcelable NativeNotificationStatsValue {
    boolean seen;
    boolean expanded;
    boolean directReplied;
    boolean snoozed;
    boolean viewedSettings;
    boolean interacted;
    int dismissalSurface;
    int dismissalSentiment;
}
