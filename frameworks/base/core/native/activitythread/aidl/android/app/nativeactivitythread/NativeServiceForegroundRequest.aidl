// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeComponentName;
import android.app.nativenotification.NativeNotificationValue;

/** @hide Service.startForeground/stopForeground facts supplied to ActivityManager. */
parcelable NativeServiceForegroundRequest {
    NativeComponentName component;
    IBinder serviceToken;
    int notificationId;
    @nullable NativeNotificationValue notificationPayload;
    int flags;
    int foregroundServiceType;
}
