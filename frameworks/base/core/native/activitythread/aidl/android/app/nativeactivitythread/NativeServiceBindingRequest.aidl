// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeIntent;

/** @hide Context bindService facts supplied to ActivityManager. */
parcelable NativeServiceBindingRequest {
    NativeIntent intent;
    IBinder connection;
    long flags;
    @nullable String instanceName;
    String callingPackage;
    int userId;
    @nullable IBinder token;
}
