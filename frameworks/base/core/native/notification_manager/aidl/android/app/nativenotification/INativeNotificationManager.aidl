// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeNotificationValue;
import android.app.nativenotification.NativeNotificationChannel;
import android.app.nativenotification.NativeCondition;
import android.app.nativenotification.NativeAdjustmentValue;

/** The original notification Binder owner, translated to reached Native value projections. */
interface INativeNotificationManager {
    void enqueueNotificationWithTag(String pkg, String opPkg, @nullable String tag, int id,
            in NativeNotificationValue notification, int userId);
    void cancelNotificationWithTag(String pkg, String opPkg, @nullable String tag, int id,
            int userId);
    void deleteNotificationChannel(String pkg, String channelId);
    void createNotificationChannels(String pkg, in NativeNotificationChannel[] channels);
    oneway void notifyConditions(@nullable String pkg, in @nullable IBinder provider,
            in @nullable NativeCondition[] conditions);
    // Original INotificationManager synchronous Assistant call on this same published Binder.
    void applyEnqueuedAdjustmentFromAssistant(in IBinder token,
            in NativeAdjustmentValue adjustment);
}
