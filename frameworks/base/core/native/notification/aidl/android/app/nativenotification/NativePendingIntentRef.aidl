// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** One retained PendingIntent target Binder in Notification.allPendingIntents. */
parcelable NativePendingIntentRef {
    IBinder target;
}
