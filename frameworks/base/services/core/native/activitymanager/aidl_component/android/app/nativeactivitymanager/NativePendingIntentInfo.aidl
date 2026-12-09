// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

/** @hide Visibility-filtered creator facts for one PendingIntent record. */
parcelable NativePendingIntentInfo {
    @nullable String creatorPackage;
    int creatorUid = -1;
    boolean immutable;
    int type;
}
