// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeIntent;

/** @hide One `ServiceStartArgs` delivery owned by ActiveServices. */
parcelable NativeServiceStartArgs {
    boolean taskRemoved;
    int startId;
    int flags;
    @nullable NativeIntent intent;
    byte[] ownerPayload;
}
