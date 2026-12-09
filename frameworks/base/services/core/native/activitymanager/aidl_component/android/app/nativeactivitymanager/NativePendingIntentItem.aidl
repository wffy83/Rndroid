// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.app.nativeactivitythread.NativeIntent;

/** @hide One structural Intent plus the action owner's typed opaque parcel. */
parcelable NativePendingIntentItem {
    NativeIntent intent;
    byte[] ownerPayload;
    @nullable String resolvedType;
}
