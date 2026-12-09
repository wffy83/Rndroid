// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeIntent;

/** @hide Context start/stop service facts supplied to ActivityManager. */
parcelable NativeServiceRequest {
    NativeIntent intent;
    byte[] ownerPayload;
    String callingPackage;
    @nullable String callingFeatureId;
    int userId;
    boolean requireForeground;
}
