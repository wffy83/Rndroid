// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Folded Native projection of Android 14 HistoricalOpsRequest. */
parcelable NativeHistoricalOpsRequest {
    long beginTimeMillis;
    long endTimeMillis;
    int historyFlags;
    boolean filterByUid;
    int uid;
    boolean filterByPackageName;
    @nullable String packageName;
    boolean filterByAttributionTag;
    @nullable String attributionTag;
    boolean filterByOpCodes;
    @nullable int[] opCodes;
    int flags;
}
