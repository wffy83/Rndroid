// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide One flattened aggregate AppOps history state/flag bucket. */
parcelable NativeHistoricalAggregateEntry {
    int opCode;
    int uid;
    String packageName;
    @nullable String attributionTag;
    int uidState;
    int flags;
    long accessCount;
    long rejectCount;
    long accessDurationMillis;
}
