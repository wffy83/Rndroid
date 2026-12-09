// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeNotificationChannelValue;

/** NotificationChannel fields passed to the original NMS channel registration authority. */
parcelable NativeNotificationChannel {
    NativeNotificationChannelValue value;
}
