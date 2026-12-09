// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeHistoricalAggregateEntry;

/** @hide Aggregate payload accepted by the AppOps history TestApi. */
parcelable NativeHistoricalOps {
    long beginTimeMillis;
    long endTimeMillis;
    NativeHistoricalAggregateEntry[] aggregateEntries;
}
