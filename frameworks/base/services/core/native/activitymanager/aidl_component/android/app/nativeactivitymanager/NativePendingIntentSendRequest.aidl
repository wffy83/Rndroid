// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.app.nativeactivitymanager.NativePendingIntentItem;
import android.app.nativeactivitymanager.NativePendingIntentOptions;

/** @hide Values supplied by the process invoking an existing PendingIntent record. */
parcelable NativePendingIntentSendRequest {
    int code;
    @nullable NativePendingIntentItem fillIn;
    @nullable IBinder allowlistToken;
    @nullable String requiredPermission;
    int flagsMask;
    int flagsValues;
    NativePendingIntentOptions options;
}
