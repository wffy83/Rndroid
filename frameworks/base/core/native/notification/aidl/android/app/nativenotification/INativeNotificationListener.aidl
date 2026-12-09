// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeNotificationChannelValue;
import android.app.nativenotification.NativeNotificationStatsValue;
import android.app.nativenotification.NativeRankingUpdate;

/** NMS-to-app callbacks. Values are Native typed; Binder identity and oneway order are original. */
oneway interface INativeNotificationListener {
    void onListenerConnected(in NativeRankingUpdate update);
    // Holder is carried as its stable Binder identity; APP creates no proxy or descriptor
    // probe until the original synchronous get() call inside the callback.
    void onNotificationPosted(in IBinder holder,
            in NativeRankingUpdate update);
    void onNotificationRemoved(in IBinder holder,
            in NativeRankingUpdate update, in NativeNotificationStatsValue stats, int reason);
    void onNotificationRankingUpdate(in NativeRankingUpdate update);
    void onNotificationEnqueuedWithChannel(in IBinder holder,
            in NativeNotificationChannelValue channel, in NativeRankingUpdate update);
    // UserHandle's nullable reference and signed identifier are distinct facts. The Native
    // callback carries both without adding a Java Parcelable compatibility representation.
    void onNotificationChannelModification(@nullable String pkgName, boolean hasUser,
            int userId, in @nullable NativeNotificationChannelValue channel,
            int modificationType);
}
