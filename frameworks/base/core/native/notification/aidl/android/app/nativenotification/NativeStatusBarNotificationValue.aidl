// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeNotificationValue;

/** One SBN clone from NMS's original TrimCache; the Holder transfers it exactly once. */
parcelable NativeStatusBarNotificationValue {
    String packageName;
    String opPackageName;
    int id;
    @nullable char[] tag;
    int uid;
    int initialPid;
    NativeNotificationValue notification;
    int userId;
    long postTimeMillis;
    @nullable char[] overrideGroupKey;
    @nullable char[] group;
    @nullable char[] sortKey;
    @nullable char[] groupingChannelId;
    boolean hasInstanceId;
    int instanceId;
}
