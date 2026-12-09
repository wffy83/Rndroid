// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeBroadcastResult;
import android.app.nativeactivitythread.NativeIntent;

/** @hide One receiver delivery scheduled through the application-thread Binder. */
parcelable NativeBroadcastDelivery {
    NativeIntent intent;
    byte[] ownerPayload;
    NativeBroadcastResult result;
    boolean ordered;
    boolean sticky;
    boolean assumeDelivered;
    int sendingUserId;
    int sendingUid = -1;
    @nullable String sendingPackage;
}
