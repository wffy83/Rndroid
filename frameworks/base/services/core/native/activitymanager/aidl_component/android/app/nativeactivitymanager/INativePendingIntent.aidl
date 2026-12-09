// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.app.nativeactivitythread.INativeApplicationThread;
import android.app.nativeactivitymanager.NativePendingIntentInfo;
import android.app.nativeactivitymanager.NativePendingIntentSendRequest;

/** @hide Binder record retained by ActivityManager independently of its creator process. */
interface INativePendingIntent {
    int send(in @nullable INativeApplicationThread caller,
            in NativePendingIntentSendRequest request, @nullable IBinder finishedReceiver);
    void cancel();
    boolean registerCancelListener(IBinder listener);
    void unregisterCancelListener(IBinder listener);
    NativePendingIntentInfo getInfo();
    int getFlags();
}
