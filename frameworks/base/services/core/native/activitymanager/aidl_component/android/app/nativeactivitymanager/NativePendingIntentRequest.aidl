// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.app.nativeactivitymanager.NativePendingIntentItem;
import android.app.nativeactivitymanager.NativePendingIntentOptions;

/** @hide Creator request for ActivityManager's PendingIntentController. */
parcelable NativePendingIntentRequest {
    int type;
    String packageName;
    @nullable String featureId;
    @nullable IBinder activityToken;
    @nullable String resultWho;
    int requestCode;
    NativePendingIntentItem[] intents;
    int flags;
    NativePendingIntentOptions options;
    int userId;
}
